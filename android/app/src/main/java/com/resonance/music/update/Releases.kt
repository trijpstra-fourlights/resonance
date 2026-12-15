package com.resonance.music.update

import org.json.JSONArray

/**
 * One GitHub release that carries the phone's APK.
 *
 * The release workflow (`.github/workflows/release.yml`) names the APK
 * `resonance-$VERSION-android.apk` on both the rolling `dev` prerelease and a
 * tagged `vX.Y.Z` release, and puts a `SHA256SUMS` beside it. The version is
 * read from the asset's name rather than the tag, because the `dev` tag names
 * no version at all.
 *
 * [apkUrl] and [sumsUrl] are the API's asset addresses
 * (`/repos/{owner}/{repo}/releases/assets/{id}`), not the browser download
 * links: the API address answers `Accept: application/octet-stream` with the
 * file (by way of a redirect to signed storage). It was chosen while the
 * repository was private, when only the API address took a token; the
 * repository is public since 2026-12-15 and no token is sent, but the API
 * address serves a public repository the same way.
 */
data class ApkRelease(
    val tag: String,
    val version: String,
    val versionCode: Int,
    val prerelease: Boolean,
    val apkName: String,
    val apkUrl: String,
    val apkSize: Long,
    val sumsUrl: String?,
    val publishedAt: String
)

object Releases {
    private val APK_NAME = Regex("""^resonance-(\d+\.\d+\.\d+)-android\.apk$""")
    private val VERSION = Regex("""^(\d+)\.(\d+)\.(\d+)$""")
    private val HEX64 = Regex("""^[0-9a-fA-F]{64}$""")

    /** The phone's whole version number for `X.Y.Z`: `X*10000 + Y*100 + Z`,
     *  the rule `build-all.sh` writes into `build.gradle.kts` and
     *  `src/version.rs` keeps as `PHONE_VERSION_CODE`. Null for anything that
     *  rule cannot write (a part of 100 or more, or not three numbers). */
    fun versionCode(version: String): Int? {
        val m = VERSION.matchEntire(version) ?: return null
        val (major, minor, patch) = m.destructured.toList().map { it.toIntOrNull() ?: return null }
        if (minor > 99 || patch > 99 || major > 20_000) return null
        return major * 10_000 + minor * 100 + patch
    }

    /** Every published release in GitHub's answer that carries a finished APK
     *  upload, in the order GitHub gave them. Drafts, releases without an APK
     *  and unreadable entries are left out; an answer that is not a list at all
     *  reads as nothing. */
    fun parse(json: String): List<ApkRelease> {
        val list = runCatching { JSONArray(json) }.getOrNull() ?: return emptyList()
        val out = mutableListOf<ApkRelease>()
        for (i in 0 until list.length()) {
            val r = list.optJSONObject(i) ?: continue
            if (r.optBoolean("draft", false)) continue
            val assets = r.optJSONArray("assets") ?: continue
            var apk: ApkRelease? = null
            var sums: String? = null
            for (j in 0 until assets.length()) {
                val a = assets.optJSONObject(j) ?: continue
                if (a.optString("state", "uploaded") != "uploaded") continue
                val name = a.optString("name")
                val url = a.optString("url").takeIf { it.startsWith("https://") || it.startsWith("http://") }
                    ?: continue
                if (name == "SHA256SUMS") {
                    sums = url
                    continue
                }
                val version = APK_NAME.matchEntire(name)?.groupValues?.get(1) ?: continue
                val code = versionCode(version) ?: continue
                apk = ApkRelease(
                    tag = r.optString("tag_name"),
                    version = version,
                    versionCode = code,
                    prerelease = r.optBoolean("prerelease", false),
                    apkName = name,
                    apkUrl = url,
                    apkSize = a.optLong("size", -1L),
                    sumsUrl = null,
                    publishedAt = r.optString("published_at")
                )
            }
            if (apk != null) out += apk.copy(sumsUrl = sums)
        }
        return out
    }

    /** The newest release newer than the build installed ([installedCode]), or
     *  null when there is none. With [includeDev] off, the rolling `dev`
     *  prerelease (and any other prerelease) is not considered. */
    fun pick(releases: List<ApkRelease>, installedCode: Int, includeDev: Boolean): ApkRelease? =
        releases
            .filter { includeDev || !it.prerelease }
            .filter { it.versionCode > installedCode }
            .maxByOrNull { it.versionCode }

    /** The SHA-256 that a `SHA256SUMS` file (`sha256sum` output: the hex, two
     *  spaces or a space and `*`, the name) states for [fileName], lower-cased;
     *  null when it names no such file or the hex is not a SHA-256. */
    fun sha256From(sums: String, fileName: String): String? {
        for (raw in sums.lineSequence()) {
            val line = raw.trim()
            val cut = line.indexOfFirst { it == ' ' || it == '\t' }
            if (cut <= 0) continue
            val hex = line.substring(0, cut)
            val name = line.substring(cut).trim().removePrefix("*").removePrefix("./")
            if (name == fileName && HEX64.matches(hex)) return hex.lowercase()
        }
        return null
    }
}
