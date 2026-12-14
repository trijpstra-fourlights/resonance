package com.resonance.music.update

import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.ConnectivityManager
import android.os.Build
import com.resonance.music.BUILD_VERSION
import com.resonance.music.update.UpdatePolicy.Decision
import com.resonance.music.update.UpdatePolicy.Trigger
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import okhttp3.OkHttpClient
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.util.TimeZone
import java.util.concurrent.TimeUnit

/** Where the updater stands, for the Settings screen. */
enum class UpdatePhase { IDLE, CHECKING, UP_TO_DATE, AVAILABLE, DOWNLOADING, READY, INSTALLING, FAILED }

data class UpdateStatus(
    val phase: UpdatePhase = UpdatePhase.IDLE,
    /** One sentence saying where things stand, written for the person. */
    val line: String = "",
    /** The newer version GitHub has, when one is known. */
    val available: String? = null,
    /** Download progress, 0..1, while [phase] is [UpdatePhase.DOWNLOADING]. */
    val progress: Float? = null,
    val lastCheckAt: Long = 0L,
    val hasToken: Boolean = false,
    val includeDev: Boolean = true
)

/**
 * The phone updating itself from the repository's GitHub releases.
 *
 * The person's request of 2026-12-14: *"add auto-update for the android apk
 * based on polling the github releases once per 4 hours between 8 am and
 * 10pm. And whenever the settings is opened as well. Make sure to properly
 * debounce this. If a new APK is there, use the android internal update
 * mechanism to update it."*
 *
 * One object per process. Three doors lead in — the hourly WorkManager tick
 * ([UpdateWorker] → [tick]), opening Settings and "Check now" ([request]) —
 * and all three go through the same two guards:
 *
 * 1. **One at a time.** A check holds [running]; a door knocked while one runs
 *    does nothing, and the running check's result is what the screen shows.
 * 2. **The stored clock.** [UpdatePolicy.decide] against the time the last
 *    check began, kept in this app's preferences, so neither a process restart
 *    nor another door resets the four hours (tick), the quarter of an hour
 *    (Settings) or the ten seconds (the button).
 *
 * A check reads the release list (conditionally: an unchanged list is a free
 * `304`), picks the newest APK newer than the installed build — the rolling
 * `dev` prerelease included when "Dev builds" is on ([Releases.pick]) —
 * downloads it on an unmetered network (any network when the person taps
 * Install), checks it against `SHA256SUMS`, its package name and its version,
 * and hands it to Android's installer ([ApkInstaller]) when nothing has played
 * for a while ([UpdatePolicy.quietEnough]). An update held back by the music
 * is tried again on the next hourly tick.
 */
class Updater private constructor(context: Context) {
    private val app = context.applicationContext
    private val prefs = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    private val token = UpdateToken(app)
    private val dir = File(app.cacheDir, "updates")
    private val listCache = File(dir, "releases.json")
    private val http = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .build()
    private val github = GitHubReleases(
        http,
        GitHubReleases.releasesUrl(GitHubReleases.REPO, UpdatePolicy.RELEASES_PER_PAGE),
        "Resonance-Android/$BUILD_VERSION"
    )
    private val running = Mutex()
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** Bumped by every change of the person's own settings (token, "Dev
     *  builds"): a check that began under the old ones stops before it writes
     *  its pick, downloads or installs, and the forced check queued behind it
     *  answers instead. */
    @Volatile
    private var generation = 0

    // Built from plain preferences only, so the first `get` (on the main
    // thread, from Settings) never waits on the Keystore or the disk; the rest
    // is read on the updater's own thread.
    private val _status = MutableStateFlow(restored())
    val status: StateFlow<UpdateStatus> = _status.asStateFlow()

    init {
        scope.launch {
            running.withLock {
                runCatching {
                    forgetInstalled()
                    val hasToken = token.get() != null
                    prefs.edit().putBoolean(K_HAS_TOKEN, hasToken).apply()
                    publish(_status.value.copy(hasToken = hasToken, available = storedPick()?.version))
                }
            }
        }
    }

    // ── the doors ────────────────────────────────────────────────────────────

    /** Opening Settings, or "Check now". Returns at once; the outcome arrives
     *  on [status]. */
    fun request(trigger: Trigger) {
        scope.launch { check(trigger) }
    }

    /** The hourly WorkManager tick: a check when one is due inside the window,
     *  otherwise only an install of an update already downloaded and held back. */
    suspend fun tick() = check(Trigger.SCHEDULED)

    /** "Install" in Settings: the known newer version, downloaded on any
     *  network if it is not on the phone yet, installed even while music plays
     *  and even if it was turned down before. Waits for a running check. */
    fun installNow() {
        scope.launch {
            running.withLock {
                runCatching { installNowLocked() }.onFailure { failed(it) }
            }
        }
    }

    /** Keeps a new token (see [UpdateToken]) and checks with it straight
     *  away. False, with nothing written, when [value] cannot be a token; the
     *  encrypted write itself happens on the updater's own thread. */
    fun saveToken(value: String): Boolean {
        if (!UpdateToken.acceptable(value)) return false
        generation++
        scope.launch {
            if (token.set(value)) {
                forgetList()
                prefs.edit().putBoolean(K_HAS_TOKEN, true).apply()
                publish(_status.value.copy(hasToken = true))
                check(Trigger.MANUAL, force = true)
            } else {
                settle(UpdatePhase.FAILED, "The token could not be stored on this phone.")
            }
        }
        return true
    }

    fun forgetToken() {
        generation++
        prefs.edit().putBoolean(K_HAS_TOKEN, false).apply()
        publish(_status.value.copy(hasToken = false))
        scope.launch {
            token.clear()
            forgetList()
        }
    }

    /** "Dev builds": whether the rolling `dev` prerelease counts as an update. */
    fun setIncludeDev(on: Boolean) {
        generation++
        prefs.edit().putBoolean(K_INCLUDE_DEV, on).remove(K_PICK).apply()
        publish(_status.value.copy(includeDev = on, available = null))
        refresh()
    }

    private fun refresh() {
        scope.launch { check(Trigger.MANUAL, force = true) }
    }

    /** Whether Android lets this app install packages ("Install unknown apps"
     *  for Resonance). Before Android 8 the manifest permission is enough. */
    fun mayInstallPackages(): Boolean =
        Build.VERSION.SDK_INT < 26 || app.packageManager.canRequestPackageInstalls()

    // ── a check ──────────────────────────────────────────────────────────────

    /** [force]: a check the person's own change asked for (a token saved, "Dev
     *  builds" switched) — it waits for a running check instead of being
     *  answered by it, and is not debounced, since the running one used the
     *  old setting. */
    private suspend fun check(trigger: Trigger, force: Boolean = false) = withContext(Dispatchers.IO) {
        // One at a time: a door knocked while a check runs is answered by it.
        if (force) running.lock() else if (!running.tryLock()) return@withContext
        try {
            checkLocked(trigger, force)
        } catch (t: Throwable) {
            failed(t)
        } finally {
            running.unlock()
        }
    }

    private fun checkLocked(trigger: Trigger, force: Boolean) {
        val gen = generation
        val now = System.currentTimeMillis()
        val zone = TimeZone.getDefault()
        val decision = if (force) Decision.CHECK else UpdatePolicy.decide(trigger, now, prefs.getLong(K_LAST_CHECK, 0L), zone)
        if (decision == Decision.OUTSIDE_WINDOW) return
        if (decision == Decision.TOO_SOON) {
            // GitHub is not asked again, but an update already on the phone and
            // held back (music playing, a prompt not answered) may go in now.
            installReadyIfAllowed(trigger, now)
            return
        }
        prefs.edit().putLong(K_LAST_CHECK, now).apply()
        publish(_status.value.copy(phase = UpdatePhase.CHECKING, line = "Asking GitHub for a newer build…", lastCheckAt = now, progress = null))

        val found = try {
            lookUp()
        } catch (e: IOException) {
            settle(UpdatePhase.FAILED, "Could not reach GitHub (${e.message ?: e.javaClass.simpleName}); the next check tries again.")
            return
        }
        when (found) {
            is Found.Refused -> settle(UpdatePhase.FAILED, found.reason)
            Found.None -> {
                prefs.edit().remove(K_PICK).apply()
                clearDownloads(keep = null)
                settle(UpdatePhase.UP_TO_DATE, "This is the newest build ($BUILD_VERSION).", available = null)
            }
            is Found.Newer -> {
                val r = found.release
                if (gen != generation) return
                prefs.edit().putString(K_PICK, toJson(r).toString()).apply()
                val onFile = readyApk(r)
                if (onFile == null && isMetered()) {
                    settle(
                        UpdatePhase.AVAILABLE,
                        "${r.version} is out. It downloads on Wi-Fi, or tap Install to fetch it now.",
                        available = r.version
                    )
                    return
                }
                val apk = onFile ?: fetch(r)
                if (gen != generation) return
                // the clock again: the download may have taken minutes, and a
                // play in them has to count (UpdatePolicy.quietEnough)
                installIfAllowed(trigger, System.currentTimeMillis(), r, apk)
            }
        }
    }

    private sealed class Found {
        data class Newer(val release: ApkRelease) : Found()
        data object None : Found()
        data class Refused(val reason: String) : Found()
    }

    private fun lookUp(): Found {
        val cached = listCache.takeIf { it.isFile }?.let { runCatching { it.readText() }.getOrNull() }
        val etag = if (cached != null) prefs.getString(K_ETAG, null) else null
        val body = when (val listing = github.list(token.get(), etag)) {
            is GitHubReleases.Listing.Fresh -> {
                dir.mkdirs()
                runCatching { listCache.writeText(listing.body) }
                prefs.edit().putString(K_ETAG, listing.etag).apply()
                listing.body
            }
            GitHubReleases.Listing.NotModified -> cached ?: return Found.Refused("GitHub's answer could not be read; the next check tries again.")
            is GitHubReleases.Listing.Refused -> return Found.Refused(listing.reason)
        }
        val pick = Releases.pick(Releases.parse(body), installedCode(), includeDev())
        return if (pick == null) Found.None else Found.Newer(pick)
    }

    // ── the APK ──────────────────────────────────────────────────────────────

    /** The APK for [r] when it is already on the phone and still whole. */
    private fun readyApk(r: ApkRelease): File? {
        val file = File(dir, r.apkName)
        if (!file.isFile) return null
        if (r.apkSize >= 0 && file.length() != r.apkSize) return null
        val sum = prefs.getString(K_APK_SHA, null)
        if (sum == null || prefs.getString(K_APK_NAME, null) != r.apkName) return null
        if (!GitHubReleases.sha256(file).equals(sum, ignoreCase = true)) return null
        return if (archiveProblem(file, r) == null) file else null
    }

    /** Downloads [r]'s APK, checked against `SHA256SUMS` when the release has
     *  one, and against its own package name and version either way. */
    private fun fetch(r: ApkRelease): File {
        val t = token.get()
        // Every release the workflow publishes carries SHA256SUMS; one that
        // does not is not installed rather than installed unchecked.
        val sumsUrl = r.sumsUrl ?: throw IOException("${r.tag} carries no SHA256SUMS to check the APK against")
        val expected = Releases.sha256From(github.fetchText(sumsUrl, t), r.apkName)
            ?: throw IOException("SHA256SUMS on ${r.tag} names no ${r.apkName}")
        clearDownloads(keep = null)
        dir.mkdirs()
        val file = File(dir, r.apkName)
        publish(_status.value.copy(phase = UpdatePhase.DOWNLOADING, line = "Downloading ${r.version}…", available = r.version, progress = 0f))
        val sum = github.download(r.apkUrl, t, file, r.apkSize, expected) { p ->
            publish(_status.value.copy(progress = p))
        }
        archiveProblem(file, r)?.let { problem ->
            file.delete()
            throw IOException(problem)
        }
        prefs.edit().putString(K_APK_NAME, r.apkName).putString(K_APK_SHA, sum).apply()
        return file
    }

    /** Null when [apk] is this app at [r]'s version; otherwise what is wrong. */
    private fun archiveProblem(apk: File, r: ApkRelease): String? {
        @Suppress("DEPRECATION")
        val info = app.packageManager.getPackageArchiveInfo(apk.path, 0)
            ?: return "the downloaded file is not an APK Android can read"
        if (info.packageName != app.packageName) return "the downloaded APK is ${info.packageName}, not this app"
        val code = if (Build.VERSION.SDK_INT >= 28) info.longVersionCode.toInt() else @Suppress("DEPRECATION") info.versionCode
        if (code != r.versionCode) return "the downloaded APK is version code $code, not ${r.versionCode} as its name says"
        return null
    }

    // ── installing ───────────────────────────────────────────────────────────

    private fun installReadyIfAllowed(trigger: Trigger, now: Long) {
        if (trigger == Trigger.SCHEDULED && !UpdatePolicy.inWindow(now, TimeZone.getDefault())) return
        val r = storedPick() ?: return
        if (r.versionCode <= installedCode()) return
        val apk = readyApk(r) ?: return
        installIfAllowed(trigger, now, r, apk)
    }

    private fun installIfAllowed(trigger: Trigger, now: Long, r: ApkRelease, apk: File) {
        if (!UpdatePolicy.quietEnough(now, playing, lastPlayingAt)) {
            settle(
                UpdatePhase.READY,
                "${r.version} is downloaded. It installs once the music has been stopped a while, or tap Install.",
                available = r.version
            )
            return
        }
        val allowed = UpdatePolicy.mayAutoInstall(
            trigger, now, r.version,
            prefs.getString(K_ATTEMPT_VERSION, null), prefs.getLong(K_ATTEMPT_AT, 0L),
            prefs.getString(K_DECLINED, null)
        )
        if (!allowed) {
            val declined = prefs.getString(K_DECLINED, null) == r.version
            settle(
                UpdatePhase.READY,
                if (declined) "${r.version} is downloaded; you turned it down, so it waits for a tap on Install."
                else "${r.version} is downloaded and waiting for your yes (see the notification), or tap Install.",
                available = r.version
            )
            return
        }
        startInstall(r, apk, now)
    }

    private fun installNowLocked() {
        val r = storedPick()
        if (r == null || r.versionCode <= installedCode()) {
            settle(UpdatePhase.UP_TO_DATE, "Nothing newer is known yet; tap Check now first.", available = null)
            return
        }
        val apk = readyApk(r) ?: fetch(r)
        if (storedPick() != r) return // a setting changed while it downloaded
        prefs.edit().remove(K_DECLINED).apply()
        startInstall(r, apk, System.currentTimeMillis())
    }

    private fun startInstall(r: ApkRelease, apk: File, now: Long) {
        prefs.edit()
            .putString(K_ATTEMPT_VERSION, r.version)
            .putLong(K_ATTEMPT_AT, now)
            .putString(K_INSTALLING, r.version)
            .putBoolean(K_INSTALLING_UNSEEN, !foreground)
            .apply()
        publish(_status.value.copy(phase = UpdatePhase.INSTALLING, line = "Installing ${r.version}…", available = r.version, progress = null))
        // No session is current while the old ones are abandoned, so their
        // "aborted" answers are not taken for the person turning this one down.
        prefs.edit().putInt(K_SESSION, SESSION_REPLACING).commit()
        ApkInstaller.install(app, apk, r.version, requireUserAction = foreground) { id ->
            prefs.edit().putInt(K_SESSION, id).commit()
        }
    }

    /** Whether [sessionId] is the install session started last (or no
     *  session was ever recorded, or Android named none). */
    internal fun isCurrentSession(sessionId: Int): Boolean {
        val current = prefs.getInt(K_SESSION, -1)
        return current == -1 || sessionId == -1 || sessionId == current
    }

    // ── Android's answers ([InstallResultReceiver]) ─────────────────────────

    internal fun onNeedsConfirmation(confirm: Intent, version: String) {
        settle(UpdatePhase.READY, "$version is ready and needs your yes to install.", available = version)
        if (foreground) {
            val shown = runCatching { app.startActivity(Intent(confirm).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }.isSuccess
            if (shown) return
        }
        UpdateNotices.confirm(app, confirm, version)
    }

    internal fun onInstalled(version: String) {
        UpdateNotices.clearConfirm(app)
        settle(UpdatePhase.UP_TO_DATE, "Updated to $version.", available = null)
    }

    internal fun onInstallFailed(version: String, status: Int, message: String?) {
        if (status == PackageInstaller.STATUS_FAILURE_ABORTED) {
            prefs.edit().putString(K_DECLINED, version).apply()
            settle(UpdatePhase.READY, "$version was not installed (turned down). Tap Install when you want it.", available = version)
            return
        }
        val why = when (status) {
            PackageInstaller.STATUS_FAILURE_CONFLICT, PackageInstaller.STATUS_FAILURE_INCOMPATIBLE ->
                "this copy is signed with a different key than the release; uninstall it once and install the release APK by hand"
            PackageInstaller.STATUS_FAILURE_STORAGE -> "there is not enough free space"
            PackageInstaller.STATUS_FAILURE_BLOCKED -> "Android blocked the install"
            PackageInstaller.STATUS_FAILURE_INVALID -> "Android could not read the APK"
            else -> message?.takeIf { it.isNotBlank() } ?: "Android gave status $status"
        }
        settle(UpdatePhase.FAILED, "$version could not be installed: $why.", available = version)
    }

    /** The new copy's first word after an update: clear the download, and say
     *  so in a notification when it happened with the app off screen. */
    internal fun onReplaced() {
        val was = prefs.getString(K_INSTALLING, null)
        val unseen = prefs.getBoolean(K_INSTALLING_UNSEEN, false)
        prefs.edit().remove(K_INSTALLING).remove(K_INSTALLING_UNSEEN).remove(K_DECLINED).apply()
        UpdateNotices.clearConfirm(app)
        forgetInstalled()
        if (was != null && was == BUILD_VERSION) {
            settle(UpdatePhase.UP_TO_DATE, "Updated to $BUILD_VERSION.", available = null)
            if (unseen) UpdateNotices.updated(app, BUILD_VERSION)
        }
    }

    // ── state ────────────────────────────────────────────────────────────────

    /** Drops what an update already installed made stale: the remembered
     *  release and its APK when the installed build is as new. */
    private fun forgetInstalled() {
        val r = storedPick()
        if (r == null || r.versionCode <= installedCode()) {
            prefs.edit().remove(K_PICK).apply()
            clearDownloads(keep = null)
        }
    }

    private fun clearDownloads(keep: String?) {
        dir.listFiles()?.forEach { f ->
            if (f.name.endsWith(".apk") || f.name.endsWith(".part")) {
                if (f.name != keep) f.delete()
            }
        }
        if (keep == null) prefs.edit().remove(K_APK_NAME).remove(K_APK_SHA).apply()
    }

    private fun forgetList() {
        listCache.delete()
        prefs.edit().remove(K_ETAG).apply()
    }

    private fun includeDev(): Boolean = prefs.getBoolean(K_INCLUDE_DEV, true)

    private fun installedCode(): Int = runCatching {
        @Suppress("DEPRECATION")
        val info = app.packageManager.getPackageInfo(app.packageName, 0)
        if (Build.VERSION.SDK_INT >= 28) info.longVersionCode.toInt() else @Suppress("DEPRECATION") info.versionCode
    }.getOrElse { Releases.versionCode(BUILD_VERSION) ?: 0 }

    private fun isMetered(): Boolean {
        val cm = app.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return true
        return cm.isActiveNetworkMetered
    }

    private fun storedPick(): ApkRelease? =
        prefs.getString(K_PICK, null)?.let { runCatching { fromJson(JSONObject(it)) }.getOrNull() }

    /** A final state: shown, and kept so it is still there after a restart. */
    private fun settle(phase: UpdatePhase, line: String, available: String? = _status.value.available) {
        prefs.edit().putString(K_LINE, line).putString(K_PHASE, phase.name).apply()
        publish(_status.value.copy(phase = phase, line = line, available = available, progress = null))
    }

    private fun failed(t: Throwable) {
        val what = t.message?.takeIf { it.isNotBlank() } ?: t.javaClass.simpleName
        settle(UpdatePhase.FAILED, "The update stopped: $what.")
    }

    private fun publish(s: UpdateStatus) {
        _status.value = s
    }

    private fun restored(): UpdateStatus {
        val pick = storedPick()
        val phase = prefs.getString(K_PHASE, null)
            ?.let { runCatching { UpdatePhase.valueOf(it) }.getOrNull() }
            ?.takeIf { it in FINAL_PHASES }
            ?: UpdatePhase.IDLE
        return UpdateStatus(
            phase = if (pick == null && phase in PICK_PHASES) UpdatePhase.UP_TO_DATE else phase,
            line = prefs.getString(K_LINE, null).orEmpty(),
            available = pick?.version,
            lastCheckAt = prefs.getLong(K_LAST_CHECK, 0L),
            hasToken = prefs.getBoolean(K_HAS_TOKEN, false),
            includeDev = includeDev()
        )
    }

    companion object {
        private const val PREFS = "resonance_update"
        private const val K_LAST_CHECK = "last_check_at"
        private const val K_ETAG = "releases_etag"
        private const val K_PICK = "newer_release"
        private const val K_APK_NAME = "apk_name"
        private const val K_APK_SHA = "apk_sha256"
        private const val K_INCLUDE_DEV = "include_dev"
        private const val K_ATTEMPT_VERSION = "attempt_version"
        private const val K_ATTEMPT_AT = "attempt_at"
        private const val K_DECLINED = "declined_version"
        private const val K_INSTALLING = "installing_version"
        private const val K_INSTALLING_UNSEEN = "installing_unseen"
        private const val K_LINE = "status_line"
        private const val K_PHASE = "status_phase"
        private const val K_SESSION = "install_session"
        private const val K_HAS_TOKEN = "has_token"
        private const val SESSION_REPLACING = -2

        private val FINAL_PHASES = setOf(UpdatePhase.UP_TO_DATE, UpdatePhase.AVAILABLE, UpdatePhase.READY, UpdatePhase.FAILED)
        private val PICK_PHASES = setOf(UpdatePhase.AVAILABLE, UpdatePhase.READY)

        @Volatile
        private var instance: Updater? = null

        fun get(context: Context): Updater =
            instance ?: synchronized(this) { instance ?: Updater(context).also { instance = it } }

        /** Whether the player is playing; kept by `PlaybackService`. */
        @Volatile
        var playing: Boolean = false
            private set

        /** When the player last played (0: not since the process started). */
        @Volatile
        var lastPlayingAt: Long = 0L
            private set

        /** Whether one of the app's screens is on screen; kept by
         *  `MainActivity`. Decides prompt-now versus notification. */
        @Volatile
        var foreground: Boolean = false

        fun notePlaying(isPlaying: Boolean) {
            if (isPlaying || playing) lastPlayingAt = System.currentTimeMillis()
            playing = isPlaying
        }

        private fun toJson(r: ApkRelease): JSONObject = JSONObject()
            .put("tag", r.tag)
            .put("version", r.version)
            .put("versionCode", r.versionCode)
            .put("prerelease", r.prerelease)
            .put("apkName", r.apkName)
            .put("apkUrl", r.apkUrl)
            .put("apkSize", r.apkSize)
            .put("sumsUrl", r.sumsUrl ?: JSONObject.NULL)
            .put("publishedAt", r.publishedAt)

        private fun fromJson(o: JSONObject): ApkRelease = ApkRelease(
            tag = o.getString("tag"),
            version = o.getString("version"),
            versionCode = o.getInt("versionCode"),
            prerelease = o.optBoolean("prerelease", false),
            apkName = o.getString("apkName"),
            apkUrl = o.getString("apkUrl"),
            apkSize = o.optLong("apkSize", -1L),
            sumsUrl = if (o.isNull("sumsUrl")) null else o.optString("sumsUrl"),
            publishedAt = o.optString("publishedAt")
        )
    }
}
