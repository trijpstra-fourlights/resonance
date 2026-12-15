package com.resonance.music.play

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import com.resonance.music.data.CoverFiles
import java.io.File
import java.io.FileNotFoundException
import java.net.URI

/**
 * Covers a car can load: a read-only provider that serves one Qobuz cover
 * image per address, `content://<package>.covers/cover?u=<the cover's https
 * address>`.
 *
 * Android Auto draws a browse item's artwork only from a `content://` or
 * `android.resource://` address; for an image on the web the documented route
 * is a content provider that downloads and keeps the image the first time it
 * is asked, while the car shows a placeholder
 * (developer.android.com/training/cars/media/create-media-browser/media-artwork).
 * Media3 1.4.1 hands a browse item's artwork address to the car unchanged
 * (`LegacyConversions.convertToMediaDescriptionCompat` → `setIconUri`), so
 * the car tree's Qobuz `https` covers were never drawn — the Quick pick's
 * grid of sleeves least of all. The car tree now names its covers through
 * [uriFor]; the item that is *playing* is loaded by Media3's own bitmap
 * loader and keeps its web address.
 *
 * The files are the phone's own cover cache (`data/CoverFiles`): a cover
 * drawn on the phone is already there for the car, and the other way round.
 *
 * **What it will serve, and nothing else.** It is exported, because the
 * car's host is another app, so every address is checked before anything is
 * read or fetched:
 * - only the path `/cover`, only opened for reading (`r`);
 * - `u` must be an `https` address on a Qobuz cover host ([COVER_HOSTS]),
 *   with no user part, no port, no query and no `..`, under `/images/`, and
 *   naming a `.jpg`, `.jpeg`, `.png` or `.webp` file;
 * - and what comes back must start like a JPEG, PNG or WebP file, or it is
 *   neither served nor kept.
 * The download follows no redirect (`CoverFiles.fetch(followRedirects =
 * false)`), so it is not a way to reach any other address, nor any other
 * file.
 *
 * **Who is answered.** Only the car's own hosts ([CAR_HOSTS], by
 * `getCallingPackage()`): Android Auto on the phone, and Android
 * Automotive's media app and launcher — the packages Media3 1.4.1 itself
 * treats as the car (`MediaSessionImpl.isAutoCompanionController` /
 * `isAutomotiveController`). Any other caller, this app included, is refused
 * before the cache is looked at: `openFile` throws the same
 * `SecurityException` whether the cover is on disk or not, `getType`
 * answers null and `query` answers no one. Nothing else in the app reads
 * through the provider: the phone's screens and the now-playing art
 * (`CoverBitmapLoader`) read `CoverFiles` directly, and a queue row keeps the
 * web address. Otherwise any installed app could have the provider fetch
 * covers on the person's behalf, pushing their own covers out of the
 * 400-file cache; could tell from how long an answer took which covers were
 * there already; and, with a cover on disk served to anyone, could simply
 * ask which Qobuz covers (public, predictable per release) were cached, and
 * so which releases the person had browsed or played (the verifier's
 * findings of 2026-12-15). A cover a car's host never asked for is still on
 * disk for it once the phone's screens or the now-playing art have loaded it.
 */
class CoverProvider : ContentProvider() {

    /** The cache needs a folder, and a car may start only the media service —
     *  no screen has run `CoverCache.init` then. */
    override fun onCreate(): Boolean {
        context?.let { CoverFiles.init(it) }
        return true
    }

    /** A car's host only (see the class doc). A typed open from the car
     *  (`openTypedAssetFile` for an image type) asks this within the car's
     *  own call, so the caller is the car's host there; so is a direct
     *  `ContentResolver.getType` on Android 15 (`ContentProvider.Transport`
     *  sets the calling package first, read from Robolectric's android-all
     *  15). */
    override fun getType(uri: Uri): String? {
        if (!calledByTheCar()) return null
        val url = coverOf(uri) ?: return null
        return mimeOf(url)
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor? {
        if (mode != "r") throw SecurityException("covers are read-only")
        // Only a car's host is answered (see the class doc), before the cache
        // is looked at, so the refusal is the same whether the cover is there.
        if (!calledByTheCar()) throw SecurityException("covers are only served to the car")
        val url = coverOf(uri) ?: throw FileNotFoundException("not a cover this app serves: $uri")
        context?.let { CoverFiles.init(it) }
        val file = CoverFiles.fileFor(url) ?: throw FileNotFoundException("no cover cache")
        if (file.isFile && looksLikeAnImage(head(file))) {
            return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        }
        // The first ask: download it here, on the caller's binder thread,
        // while the car draws its placeholder.
        val bytes = CoverFiles.fetch(url, followRedirects = false)
            ?: throw FileNotFoundException("cover could not be fetched")
        if (bytes.size > CoverFiles.MAX_BYTES || !looksLikeAnImage(bytes)) {
            throw FileNotFoundException("not an image")
        }
        CoverFiles.write(file, bytes)
        if (file.isFile) return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        // a cache that cannot be written still answers, from memory
        val pipe = ParcelFileDescriptor.createPipe()
        Thread {
            runCatching { ParcelFileDescriptor.AutoCloseOutputStream(pipe[1]).use { it.write(bytes) } }
        }.start()
        return pipe[0]
    }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?
    ): Cursor? = null // to everyone: a cover is only ever opened as a file

    override fun insert(uri: Uri, values: ContentValues?): Uri? =
        throw UnsupportedOperationException("covers are read-only")

    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int =
        throw UnsupportedOperationException("covers are read-only")

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int =
        throw UnsupportedOperationException("covers are read-only")

    /** Whether the app asking is one of the car's hosts ([CAR_HOSTS]). */
    private fun calledByTheCar(): Boolean = callingPackage in CAR_HOSTS

    /** The cover address one of this provider's own addresses names, or null
     *  when [uri] is not one it serves. */
    private fun coverOf(uri: Uri): String? {
        val ctx = context ?: return null
        if (uri.scheme != "content" || uri.authority != authority(ctx)) return null
        if (uri.pathSegments != listOf(COVER_PATH)) return null
        return webCover(uri.getQueryParameter(URL_PARAM))
    }

    private fun head(file: File): ByteArray = try {
        file.inputStream().use { input ->
            val buf = ByteArray(12)
            val n = input.read(buf)
            if (n <= 0) ByteArray(0) else buf.copyOf(n)
        }
    } catch (e: Exception) {
        ByteArray(0)
    }

    companion object {
        /** The hosts Qobuz serves cover, artist and playlist images from (the
         *  `image` objects `QobuzApi.coverUrl` reads). */
        val COVER_HOSTS = setOf("static.qobuz.com")

        /** The car's hosts that may have a cover downloaded: Android Auto
         *  (`com.google.android.projection.gearhead`), and Android
         *  Automotive's media app (`com.android.car.media`) and launcher
         *  (`com.android.car.carlauncher`). These are Media3 1.4.1's own
         *  names for the car (`MediaSessionImpl.ANDROID_AUTO_PACKAGE_NAME`,
         *  `ANDROID_AUTOMOTIVE_MEDIA_PACKAGE_NAME`,
         *  `ANDROID_AUTOMOTIVE_LAUNCHER_PACKAGE_NAME`). */
        val CAR_HOSTS = setOf(
            "com.google.android.projection.gearhead",
            "com.android.car.media",
            "com.android.car.carlauncher",
        )

        private const val COVER_PATH = "cover"
        private const val URL_PARAM = "u"
        private const val AUTHORITY_SUFFIX = ".covers"
        private val IMAGE_EXTENSIONS = listOf(".jpg", ".jpeg", ".png", ".webp")

        /** `${applicationId}.covers`, as the manifest declares it. */
        fun authority(context: Context): String = context.packageName + AUTHORITY_SUFFIX

        /** The address a car loads [url] from, or null when it is not a
         *  Qobuz cover this provider would serve. A plain-`http` Qobuz
         *  address is asked for over `https`. */
        fun uriFor(context: Context, url: String): Uri? {
            val secure = if (url.startsWith("http://")) "https://" + url.removePrefix("http://") else url
            val cover = webCover(secure) ?: return null
            return Uri.Builder()
                .scheme("content")
                .authority(authority(context))
                .appendPath(COVER_PATH)
                .appendQueryParameter(URL_PARAM, cover)
                .build()
        }

        /** The web address one of this provider's addresses stands for —
         *  what the phone's own screens load and keep in a queue row; any
         *  other address is returned as it is. */
        fun webUrlOf(address: String): String {
            if (!address.startsWith("content://")) return address
            val uri = Uri.parse(address)
            if (uri.authority?.endsWith(AUTHORITY_SUFFIX) != true || uri.pathSegments != listOf(COVER_PATH)) {
                return address
            }
            return webCover(uri.getQueryParameter(URL_PARAM)) ?: address
        }

        /** [url] when it is an `https` Qobuz image address this provider
         *  serves (see the class doc), else null. */
        fun webCover(url: String?): String? {
            // Each check below refuses at least one address no other check
            // does (`CoverProviderTest.onlyAQobuzCoverIsEverServed`, each
            // loosened in turn and seen failing). An empty address has no
            // scheme, and an opaque one ("https:x") no host, so the scheme
            // and host checks refuse those.
            val parsed = try {
                URI(url ?: return null)
            } catch (e: Exception) {
                return null
            }
            if (parsed.scheme != "https") return null
            if (parsed.rawUserInfo != null || parsed.port != -1) return null
            if (parsed.rawQuery != null || parsed.rawFragment != null) return null
            val host = parsed.host?.lowercase() ?: return null
            if (host !in COVER_HOSTS) return null
            val path = parsed.rawPath ?: return null
            if (!path.startsWith("/images/")) return null
            if (path.split('/').any { it == ".." || it == "." } || path.contains('%')) return null
            if (IMAGE_EXTENSIONS.none { path.lowercase().endsWith(it) }) return null
            return url
        }

        private fun mimeOf(url: String): String {
            val path = url.lowercase()
            return when {
                path.endsWith(".png") -> "image/png"
                path.endsWith(".webp") -> "image/webp"
                else -> "image/jpeg"
            }
        }

        /** JPEG, PNG or WebP, by the first bytes. */
        fun looksLikeAnImage(bytes: ByteArray): Boolean {
            fun at(i: Int) = bytes.getOrNull(i)?.toInt()?.and(0xFF) ?: -1
            val jpeg = at(0) == 0xFF && at(1) == 0xD8 && at(2) == 0xFF
            val png = at(0) == 0x89 && at(1) == 0x50 && at(2) == 0x4E && at(3) == 0x47
            val webp = bytes.size >= 12 &&
                String(bytes, 0, 4, Charsets.US_ASCII) == "RIFF" &&
                String(bytes, 8, 4, Charsets.US_ASCII) == "WEBP"
            return jpeg || png || webp
        }
    }
}
