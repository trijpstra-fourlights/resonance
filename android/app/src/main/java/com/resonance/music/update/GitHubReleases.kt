package com.resonance.music.update

import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import java.io.File
import java.io.IOException
import java.security.MessageDigest

/**
 * The phone's conversation with GitHub's releases API.
 *
 * The repository is public (since 2026-12-15), so no call carries
 * credentials: the person asked for the token the updater used to need, typed
 * into Settings while the repository was private, to go ("token is niet
 * optioneel, hij is public. dus dat moet gewoon weg dan."). An asset is fetched
 * from its API address with `Accept: application/octet-stream`; GitHub answers
 * that with a redirect to a short-lived signed storage address.
 *
 * Without credentials GitHub allows 60 API requests an hour per address. A
 * check is one list request (and, when a newer build is found, two asset
 * requests), at most every four hours from the tick and every quarter of an
 * hour from Settings, so that is far from reached. The list is still asked for
 * conditionally (`If-None-Match` with the last `ETag`): an unchanged list is a
 * small `304` instead of the whole list again.
 *
 * No Android here: this class runs as it is in the JVM tests, against a
 * stand-in server (`GitHubReleasesTest`).
 */
class GitHubReleases(
    private val http: OkHttpClient,
    private val listUrl: String,
    private val userAgent: String
) {
    sealed class Listing {
        data class Fresh(val body: String, val etag: String?) : Listing()
        data object NotModified : Listing()
        /** GitHub answered, but not with the list. [reason] is a sentence for
         *  the Settings screen saying what to do about it. */
        data class Refused(val code: Int, val reason: String) : Listing()
    }

    /** The release list. Throws [IOException] when GitHub could not be reached
     *  at all; every answer GitHub gives is a [Listing]. */
    fun list(etag: String?): Listing {
        val req = request(listUrl)
            .header("Accept", "application/vnd.github+json")
            .apply { if (!etag.isNullOrBlank()) header("If-None-Match", etag) }
            .build()
        http.newCall(req).execute().use { res ->
            return when {
                res.code == 304 -> Listing.NotModified
                res.isSuccessful -> Listing.Fresh(res.body?.string().orEmpty(), res.header("ETag"))
                else -> Listing.Refused(res.code, refusal(res))
            }
        }
    }

    /** A small asset (the `SHA256SUMS` file) as text, at most [limit] bytes. */
    fun fetchText(url: String, limit: Long = 64 * 1024): String {
        val req = request(url).header("Accept", "application/octet-stream").build()
        http.newCall(req).execute().use { res ->
            if (!res.isSuccessful) throw IOException("GitHub answered ${res.code} for the checksum file")
            val body = res.body ?: throw IOException("GitHub sent no checksum file")
            val source = body.source()
            source.request(limit + 1)
            if (source.buffer.size > limit) throw IOException("the checksum file is larger than $limit bytes")
            return source.buffer.readUtf8()
        }
    }

    /**
     * Downloads the asset at [url] into [into], by way of `[into].part`, and
     * returns its SHA-256. The file is only renamed into place when its size is
     * [expectedSize] (when that is known, i.e. not negative) and, when
     * [expectedSha256] is given, its checksum matches; otherwise nothing is
     * left on disk and an [IOException] says which check failed.
     */
    fun download(
        url: String,
        into: File,
        expectedSize: Long,
        expectedSha256: String?,
        onProgress: (Float) -> Unit = {}
    ): String {
        val part = File(into.parentFile, into.name + ".part")
        part.parentFile?.mkdirs()
        part.delete()
        try {
            val req = request(url).header("Accept", "application/octet-stream").build()
            val digest = MessageDigest.getInstance("SHA-256")
            var written = 0L
            http.newCall(req).execute().use { res ->
                if (!res.isSuccessful) throw IOException("GitHub answered ${res.code} for the APK")
                val body = res.body ?: throw IOException("GitHub sent no APK")
                val total = if (expectedSize > 0) expectedSize else body.contentLength()
                body.byteStream().use { input ->
                    part.outputStream().use { out ->
                        val buf = ByteArray(64 * 1024)
                        var lastTenth = -1
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            out.write(buf, 0, n)
                            digest.update(buf, 0, n)
                            written += n
                            if (expectedSize in 1 until written) {
                                throw IOException("the APK is larger than the release states ($expectedSize bytes)")
                            }
                            if (total > 0) {
                                val tenth = ((written * 10) / total).toInt()
                                if (tenth != lastTenth) {
                                    lastTenth = tenth
                                    onProgress((written.toFloat() / total).coerceIn(0f, 1f))
                                }
                            }
                        }
                        out.fd.sync()
                    }
                }
            }
            if (expectedSize >= 0 && written != expectedSize) {
                throw IOException("the APK's size is $written bytes, not the $expectedSize the release states")
            }
            val sum = digest.digest().toHex()
            if (expectedSha256 != null && !sum.equals(expectedSha256, ignoreCase = true)) {
                throw IOException("the APK's checksum does not match SHA256SUMS")
            }
            into.delete()
            if (!part.renameTo(into)) throw IOException("could not move the APK into place")
            onProgress(1f)
            return sum
        } catch (e: Throwable) {
            part.delete()
            throw e
        }
    }

    private fun request(url: String): Request.Builder =
        Request.Builder().url(url)
            .header("User-Agent", userAgent)
            .header("X-GitHub-Api-Version", API_VERSION)

    /** A sentence for the Settings screen. None asks for a token: there is no
     *  token to give any more, so each says what happens next. */
    private fun refusal(res: Response): String = when {
        res.code == 429 || (res.code == 403 && res.header("X-RateLimit-Remaining") == "0") ->
            "GitHub's rate limit is used up for now; the next check tries again."
        res.code == 404 ->
            "GitHub cannot find $REPO's releases (404). Updates need the repository to be " +
                "public; the next check tries again."
        else -> "GitHub answered ${res.code}; the next check tries again."
    }

    companion object {
        /** The repository whose releases carry this app. */
        const val REPO = "trijpstra-fourlights/resonance"

        /** The REST API version every request names. */
        const val API_VERSION = "2022-11-28"

        fun releasesUrl(repo: String, perPage: Int): String =
            "https://api.github.com/repos/$repo/releases?per_page=$perPage"

        /** The SHA-256 of a file already on disk, lower-case hex. */
        fun sha256(file: File): String {
            val digest = MessageDigest.getInstance("SHA-256")
            file.inputStream().use { input ->
                val buf = ByteArray(64 * 1024)
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    digest.update(buf, 0, n)
                }
            }
            return digest.digest().toHex()
        }

        private fun ByteArray.toHex(): String = joinToString("") { "%02x".format(it) }
    }
}
