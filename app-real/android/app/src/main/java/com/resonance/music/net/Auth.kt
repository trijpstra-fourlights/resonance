package com.resonance.music.net

import okhttp3.OkHttpClient
import okhttp3.Request
import java.util.concurrent.TimeUnit

/** The credentials a Qobuz client needs: the app id, the secret the sign-in
 *  code exchange uses, and the secret `request_sig` is actually signed with.
 *
 *  The player never writes the signing secret out; it builds it at run time as
 *  `atob((b64 + tz.info + tz.extras).slice(0, len - 44))`, one branch per
 *  timezone region. This reads every region and puts `berlin` (production)
 *  first, exactly as the desktop build does. */
data class Credentials(
    val appId: String = WEB_APP_ID,
    val appSecret: String = "",
    val privateKey: String = "",
    val signingSecrets: List<String> = emptyList()
) {
    /** Every secret worth trying for a stream URL, best first. */
    fun candidates(): List<String> {
        val out = LinkedHashSet<String>()
        out.addAll(signingSecrets)
        if (privateKey.isNotBlank()) out.add(privateKey)
        if (appSecret.isNotBlank()) out.add(appSecret)
        out.add(NATIVE_OAUTH_SECRET)
        out.add(NATIVE_APP_SECRET)
        return out.toList()
    }

    companion object {
        private val client = OkHttpClient.Builder()
            .connectTimeout(20, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .build()

        fun httpGet(url: String): String {
            val req = Request.Builder().url(url).header("User-Agent", "Resonance/1.0 (Android)").get().build()
            client.newCall(req).execute().use { resp ->
                val body = resp.body?.string().orEmpty()
                if (!resp.isSuccessful) throw QobuzException("HTTP ${resp.code} for $url")
                return body
            }
        }

        /** Fetch `play.qobuz.com`, find the script it loads and read the
         *  credentials out of it.
         *
         *  Two traps are handled here, both of which stopped a real phone
         *  sign-in with *"no private_key: it could not be read from the player
         *  bundle"*:
         *
         *  1. The page names the script as `/resources/<build>/bundle.js`, and
         *     the *whole* path has to be kept. `play.qobuz.com/bundle.js` (what
         *     only the file name resolves to) still answers **HTTP 200** — with
         *     the page shell, which carries no credentials and no error, so the
         *     failure is silent. The attribute value is read from its opening
         *     quote, exactly as the desktop build reads it.
         *  2. Every unknown path answers with the same shell, so a reply is only
         *     the player's own script if it carries the player's own markers
         *     ([`looksLikePlayerScript`]). Several candidate scripts are tried
         *     in page order and the first real one wins.
         *
         *  When nothing can be read the app keeps the app id and the secrets it
         *  can sign with, and reports the failure honestly ([`unread`]) instead
         *  of handing a blank credential to the code exchange. */
        fun fetch(): Credentials {
            val html = try {
                // The sign-in page, not the bare host: play.qobuz.com answers
                // *every* path with its shell at HTTP 200, and `/login` is the
                // page that really names the player's own script. The desktop
                // build reads the same address; a phone that fetched the bare
                // host got a shell with no script reference and fell through to
                // "no private_key".
                httpGet("$WEB_PLAYER/login")
            } catch (e: Exception) {
                return unread()
            }
            for (path in findBundlePaths(html)) {
                val url = if (path.startsWith("http://") || path.startsWith("https://")) path
                else "$WEB_PLAYER$path"
                val bundle = try {
                    httpGet(url)
                } catch (e: Exception) {
                    continue
                }
                if (!looksLikePlayerScript(bundle)) continue
                val read = parseBundle(bundle)
                if (read.privateKey.isNotBlank() || read.appSecret.isNotBlank() ||
                    read.signingSecrets.isNotEmpty()
                ) return read
            }
            return unread()
        }

        /** Every script the page loads under `/resources`, in page order. The
         *  value is taken from its opening quote so the build directory is not
         *  lost; a page whose script is not called `bundle.js` still yields its
         *  scripts. Nothing is guessed: an empty list means the page carried no
         *  script reference at all. */
        fun findBundlePaths(html: String): List<String> {
            val out = LinkedHashSet<String>()
            var from = 0
            while (true) {
                val at = html.indexOf("bundle.js", from)
                if (at < 0) break
                val end = at + "bundle.js".length
                val q = maxOf(html.lastIndexOf('"', at), html.lastIndexOf('\'', at))
                if (q >= 0) {
                    val value = html.substring(q + 1, end)
                    if (value.startsWith("/") || value.startsWith("http://") ||
                        value.startsWith("https://")
                    ) out.add(value)
                }
                from = end
            }
            if (out.isEmpty()) {
                for (m in Regex("""["']((?:https?://[^"']*|/)[^"']*\.js)["']""").findAll(html)) {
                    out.add(m.groupValues[1])
                }
            }
            return out.toList()
        }

        /** Is this the player's own script, or the page shell that answers
         *  every unknown path? The shell is a few KB of markup; the script is
         *  megabytes and carries the credential markers. */
        fun looksLikePlayerScript(body: String): Boolean =
            body.contains("appSecret:\"") || body.contains("privateKey:\"") ||
                body.contains("initialSeed(\"")

        /** Nothing readable: the *original app's own pair* — its app id
         *  `312369995` and its OAuth secret as the private key — both decoded
         *  out of its native library `libqobuzsecrets.so`
         *  (`NativeSecrets.appId` @`0x7c0`, `NativeSecrets.oAuthSecret` @`0x980`).
         *
         *  This is what fixes the reported failure. The original app never reads
         *  `play.qobuz.com`: it carries this pair in native code and hands both
         *  halves to its OAuth call (`Ldvc;->a`, where `huc.e` = app id and
         *  `huc.g` = oAuthSecret are read together). A phone that cannot reach
         *  the player — a mobile network, a proxy, an offline device — could
         *  not read the web pair at all, so the sign-in stopped at a blank
         *  `private_key`. A private key belongs to the app id it was issued
         *  for, so the fallback keeps a *complete* pair rather than pairing the
         *  web app id with nothing. */
        internal fun unread(): Credentials = Credentials(
            appId = NATIVE_APP_ID,
            appSecret = NATIVE_APP_SECRET,
            privateKey = NATIVE_OAUTH_SECRET,
            signingSecrets = listOf(NATIVE_OAUTH_SECRET, NATIVE_APP_SECRET)
        )

        fun parseBundle(bundle: String): Credentials {
            val block = productionBlock(bundle) ?: bundle
            val appId = fieldAfter(block, "appId:\"").orEmpty().ifBlank { WEB_APP_ID }
            val appSecret = fieldAfter(block, "appSecret:\"").orEmpty()
                    .ifBlank { fieldAfter(bundle, "appSecret:\"").orEmpty() }
            val privateKey = fieldAfter(bundle, "privateKey:\"").orEmpty()
                    .ifBlank { fieldAfter(bundle, "private_key\":\"").orEmpty() }
            val secrets = orderedSecrets(timezoneSecrets(bundle))
            return Credentials(
                appId, appSecret, privateKey,
                if (secrets.isEmpty()) listOf(NATIVE_OAUTH_SECRET, NATIVE_APP_SECRET) else secrets
            )
        }

        private fun productionBlock(bundle: String): String? {
            val at = bundle.indexOf("production:{api:{")
            return if (at >= 0) bundle.substring(at) else null
        }

        private fun fieldAfter(hay: String, marker: String): String? {
            val at = hay.indexOf(marker)
            if (at < 0) return null
            val rest = hay.substring(at + marker.length)
            val end = rest.indexOf('"')
            return if (end > 0) rest.substring(0, end) else null
        }

        private fun initialSeedCalls(bundle: String): List<Pair<String, String>> {
            val call = "initialSeed(\""
            val out = ArrayList<Pair<String, String>>()
            var from = 0
            while (true) {
                val rel = bundle.indexOf(call, from)
                if (rel < 0) break
                val start = rel + call.length
                val end = bundle.indexOf('"', start)
                if (end < 0) break
                val b64 = bundle.substring(start, end)
                from = end
                val tail = bundle.substring(from, minOf(bundle.length, from + 400))
                val keyAt = tail.indexOf("window.utimezone.")
                val key = if (keyAt in 0..200) {
                    val r = tail.substring(keyAt + "window.utimezone.".length)
                    r.takeWhile { it.isLetterOrDigit() || it == '_' }
                } else ""
                out.add(b64 to key)
            }
            return out
        }

        private fun quotedAfter(hay: String, marker: String): String? {
            val at = hay.indexOf(marker)
            if (at < 0) return null
            val rest = hay.substring(at + marker.length)
            val end = rest.indexOf('"')
            return if (end >= 0) rest.substring(0, end) else null
        }

        /** Every per-timezone signing secret, as `(city, secret)` pairs. */
        fun timezoneSecrets(bundle: String): List<Pair<String, String>> {
            val seeds = initialSeedCalls(bundle)
            val out = ArrayList<Pair<String, String>>()
            var from = 0
            while (true) {
                val rel = bundle.indexOf("name:\"", from)
                if (rel < 0) break
                val at = rel + "name:\"".length
                val rest = bundle.substring(at)
                val end = rest.indexOf('"')
                if (end < 0) break
                val name = rest.substring(0, end)
                from = at + end
                val close = rest.indexOf('}', end).let { if (it < 0) rest.length else it }
                val tail = rest.substring(end, close)
                val info = quotedAfter(tail, "info:\"") ?: continue
                val extras = quotedAfter(tail, "extras:\"") ?: continue
                val city = name.substringAfterLast('/').lowercase()
                val seed = seeds.firstOrNull { it.second == city }?.first ?: continue
                val combined = seed + info + extras
                val cut = combined.length - 44
                if (cut <= 0) continue
                val secret = base64Decode(combined.substring(0, cut)) ?: continue
                if (out.none { it.first == city }) out.add(city to secret)
            }
            return out
        }

        private fun orderedSecrets(pairs: List<Pair<String, String>>): List<String> =
            pairs.sortedBy { if (it.first == "berlin") 0 else 1 }.map { it.second }

        fun base64Decode(s: String): String? {
            val out = ArrayList<Byte>()
            var buf = 0
            var bits = 0
            for (c in s) {
                val v = when (c) {
                    in 'A'..'Z' -> c - 'A'
                    in 'a'..'z' -> c - 'a' + 26
                    in '0'..'9' -> c - '0' + 52
                    '+' -> 62
                    '/' -> 63
                    '=' -> break
                    else -> return null
                }
                buf = (buf shl 6) or v
                bits += 6
                if (bits >= 8) {
                    bits -= 8
                    out.add(((buf shr bits) and 0xff).toByte())
                }
            }
            return try {
                String(out.toByteArray(), Charsets.UTF_8)
            } catch (e: Exception) {
                null
            }
        }
    }
}

/** The browser round-trip. On a phone the redirect comes back into the app
 *  through the `resonance://oauth` scheme the manifest declares.
 *
 *  The person confirmed (2026-11-13) that Qobuz's sign-in works on all devices,
 *  so this browser round-trip is the path used here: a real browser opens the
 *  page and hands the redirect back. The in-app reader and the paste box below
 *  are only the fallback for when a page stops at a link it cannot open. */
object OAuth {
    /** One sign-in redirect, however it arrived. */
    data class Redirect(val code: String?, val state: String?, val error: String?)

    /** Read the address Qobuz left the browser on.
     *
     *  This is the fix for the reported failure: an in-app WebView cannot open
     *  a custom scheme, it shows "net::ERR_UNKNOWN_URL_SCHEME" and never hands
     *  the URL to the app. Android's WebView does give the app the URL first,
     *  through `shouldOverrideUrlLoading`, so the app reads it there instead of
     *  letting the WebView try to navigate. The same reader takes a pasted
     *  address, a `resonance://oauth?code=…` link, a `#code=…` fragment or a
     *  bare code. */
    fun parseRedirect(raw: String): Redirect? {
        val s = raw.trim().removeSurrounding("<", ">").trim()
        if (s.isEmpty()) return null
        val query = when {
            s.contains('?') -> s.substringAfter('?').substringBefore('#')
            s.contains('#') -> s.substringAfter('#')
            s.contains('=') -> s
            // An address with no query at all: what "it opened the app and did
            // nothing" actually was — not a code.
            s.contains("://") -> return Redirect(null, null, null)
            else -> return Redirect(s, null, null)
        }
        var code: String? = null
        var state: String? = null
        var error: String? = null
        for (pair in query.split('&')) {
            if (pair.isEmpty()) continue
            val k = decode(pair.substringBefore('='))
            val v = decode(pair.substringAfter('=', ""))
            when (k) {
                "code", "code_autorisation" -> if (v.isNotBlank()) code = v
                "state" -> if (v.isNotBlank()) state = v
                "error" -> if (v.isNotBlank()) error = v
            }
        }
        return Redirect(code, state, error)
    }

    /** Percent-decode a query value without touching `android.net.Uri`, so this
     *  reader also runs in a plain JVM unit test. */
    private fun decode(s: String): String {
        if (!s.contains('%')) return s.replace('+', ' ')
        val out = java.io.ByteArrayOutputStream()
        var i = 0
        while (i < s.length) {
            val c = s[i]
            if (c == '%' && i + 2 < s.length) {
                val v = s.substring(i + 1, i + 3).toIntOrNull(16)
                if (v != null) {
                    out.write(v)
                    i += 3
                    continue
                }
            }
            if (c == '+') out.write(' '.code)
            else out.write(c.toString().toByteArray(Charsets.UTF_8))
            i++
        }
        return String(out.toByteArray(), Charsets.UTF_8)
    }

    fun authorizeUrl(appId: String, redirectUri: String, state: String): String =
        "$SIGNIN_OAUTH?ext_app_id=${QobuzApi.enc(appId)}" +
            "&redirect_url=${QobuzApi.enc(redirectUri)}&state=${QobuzApi.enc(state)}"

    /** `GET /oauth/callback?code=…&private_key=…` with `X-App-Id`; the reply
     *  carries `token` and `userId`. */
    fun exchange(appId: String, privateKey: String, code: String): Pair<String, String?> {
        if (privateKey.isBlank()) throw QobuzException(
            "Qobuz's sign-in settings could not be read from play.qobuz.com, and finishing the " +
                "sign-in needs the private key that comes with them. Check the phone's connection " +
                "and try again — or paste a token from a session that is already signed in."
        )
        val url = "$OAUTH_CALLBACK?code=${QobuzApi.enc(code)}&private_key=${QobuzApi.enc(privateKey)}"
        val req = Request.Builder().url(url).header("X-App-Id", appId)
            .header("User-Agent", "Resonance/1.0 (Android)").get().build()
        val client = OkHttpClient.Builder().connectTimeout(20, TimeUnit.SECONDS).build()
        client.newCall(req).execute().use { resp ->
            val body = resp.body?.string().orEmpty()
            val v = try {
                org.json.JSONObject(body)
            } catch (e: Exception) {
                throw QobuzException("oauth/callback: ${QobuzApi.brief(body)}")
            }
            val token = v.optString("token").ifBlank { v.optString("access_token") }
            if (token.isBlank()) throw QobuzException("the sign-in reply had no token")
            val userId = v.optString("userId").ifBlank { v.optString("user_id") }.ifBlank { null }
            return token to userId
        }
    }
}
