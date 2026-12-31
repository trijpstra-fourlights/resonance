package com.resonance.music.data

import android.content.Context
import com.resonance.music.model.PlayEvent
import com.resonance.music.model.PlaySource
import org.json.JSONArray
import org.json.JSONObject

/** Everything the app keeps between runs: the signed-in session, a cache of the
 *  account's library, the play history (`played_track`), the recent searches
 *  (capped at 150, as the original's `search_history` is) and two settings. */
class Store(context: Context) {
    private val prefs = context.applicationContext
        .getSharedPreferences("resonance", Context.MODE_PRIVATE)

    var token: String
        get() = prefs.getString("token", "").orEmpty()
        set(v) = prefs.edit().putString("token", v).apply()
    var appId: String
        get() = prefs.getString("app_id", "").orEmpty()
        set(v) = prefs.edit().putString("app_id", v).apply()
    var appSecret: String
        get() = prefs.getString("app_secret", "").orEmpty()
        set(v) = prefs.edit().putString("app_secret", v).apply()
    var privateKey: String
        get() = prefs.getString("private_key", "").orEmpty()
        set(v) = prefs.edit().putString("private_key", v).apply()
    var signingSecret: String
        get() = prefs.getString("signing_secret", "").orEmpty()
        set(v) = prefs.edit().putString("signing_secret", v).apply()
    var displayName: String
        get() = prefs.getString("display_name", "").orEmpty()
        set(v) = prefs.edit().putString("display_name", v).apply()
    var plan: String
        get() = prefs.getString("plan", "").orEmpty()
        set(v) = prefs.edit().putString("plan", v).apply()
    var userId: String
        get() = prefs.getString("user_id", "").orEmpty()
        set(v) = prefs.edit().putString("user_id", v).apply()

    /** 0…1, how much of a batch is drawn from outside the taste profile. Read
     *  from the settings in use, so the slider and a template agree. */
    var exploration: Float
        get() = settings().tuning.share()
        set(v) {
            val s = settings()
            saveSettings(s.copy(tuning = s.tuning.copy(explorationShare = v.coerceIn(0f, 1f))))
        }

    /** The engine's settings in use: the knob values, the name of the template
     *  they came from and every template kept here. */
    fun settings(): Settings = this.settingsStore.load()

    fun saveSettings(s: Settings) = settingsStore.save(s)

    val settingsStore: SettingsStore by lazy { SettingsStore(prefs) }

    /** Qobuz format id: 5 = MP3 320, 6 = FLAC 16/44.1, 7 = FLAC 24/96. */
    var formatId: Int
        get() = prefs.getInt("format_id", 6)
        set(v) = prefs.edit().putInt("format_id", v).apply()

    /** The output gain, 0…1 — the original's own rule is applied to it wherever
     *  it is used (`play.Gain`, from `libusbaudio.so` `nativeSetGain` @ 0x60f4).
     *  A fresh copy starts at the default the original allocates its audio
     *  pipeline with. */
    var gain: Float
        get() = prefs.getFloat("gain", 1.0f)
        set(v) = prefs.edit().putFloat("gain", v).apply()

    var demoSeeded: Boolean
        get() = prefs.getBoolean("demo_seeded", false)
        set(v) = prefs.edit().putBoolean("demo_seeded", v).apply()

    val isSignedIn: Boolean get() = token.isNotBlank()

    fun saveSession(
        token: String, appId: String, appSecret: String, privateKey: String,
        signingSecret: String, name: String, plan: String, userId: String
    ) {
        prefs.edit()
            .putString("token", token)
            .putString("app_id", appId)
            .putString("app_secret", appSecret)
            .putString("private_key", privateKey)
            .putString("signing_secret", signingSecret)
            .putString("display_name", name)
            .putString("plan", plan)
            .putString("user_id", userId)
            .apply()
    }

    fun clearSession() {
        prefs.edit()
            .remove("token").remove("display_name").remove("plan").remove("user_id")
            .apply()
    }

    // ── library cache ────────────────────────────────────────────────────────

    fun saveLibrary(tracksJson: JSONArray) {
        prefs.edit().putString("library", tracksJson.toString()).apply()
    }

    fun loadLibrary(): JSONArray? {
        val raw = prefs.getString("library", null) ?: return null
        return try {
            JSONArray(raw)
        } catch (e: Exception) {
            null
        }
    }

    fun saveLibraryExtras(extras: JSONObject) {
        prefs.edit().putString("library_extras", extras.toString()).apply()
    }

    fun loadLibraryExtras(): JSONObject? {
        val raw = prefs.getString("library_extras", null) ?: return null
        return try {
            JSONObject(raw)
        } catch (e: Exception) {
            null
        }
    }

    fun clearLibrary() = prefs.edit().remove("library").remove("library_extras").apply()

    // ── the Qobuz pull (discoveries), migrated to cacheDir/candidates-<user>.json ─

    /** Legacy SharedPreferences bulk upstream blob, read once during migration
     *  to `cacheDir/candidates-<user>.json` and then removed from prefs XML. */
    fun takeLegacyUpstream(): Pair<JSONObject, Long>? {
        val raw = prefs.getString("upstream", null) ?: return null
        val at = prefs.getLong("upstream_at", 0L)
        prefs.edit().remove("upstream").apply()
        val parsed = try {
            JSONObject(raw)
        } catch (e: Exception) {
            null
        } ?: return null
        return parsed to at
    }

    /** When the kept pull was made (epoch ms), 0 when there is none. */
    fun upstreamPulledAt(): Long = prefs.getLong("upstream_at", 0L)

    fun setUpstreamPulledAt(pulledAt: Long) {
        prefs.edit().putLong("upstream_at", pulledAt).apply()
    }

    fun clearUpstream() = prefs.edit().remove("upstream").remove("upstream_at").apply()

    // ── play history ─────────────────────────────────────────────────────────

    /** Rows are stored with an absolute timestamp, so "how long ago" survives a
     *  restart; the engines want seconds before now. */
    fun saveHistory(rows: List<Triple<String, Long, Pair<Boolean, PlaySource>>>) {
        saveHistoryRows(rows.map { (qid, at, rest) -> PlayLog.row(qid, at, rest.first, rest.second) })
    }

    /** Writes the play log row by row, **every key kept** — `skipped` and
     *  `outcome` (2026-12-14) included. A rewrite of the log (a new play, the
     *  library seeds) goes through here, so an outcome written once is never
     *  dropped by the next rewrite. */
    fun saveHistoryRows(rows: List<JSONObject>) {
        val arr = JSONArray()
        for (o in rows) arr.put(o)
        prefs.edit().putString("history", arr.toString()).apply()
    }

    fun loadHistory(): List<JSONObject> {
        val raw = prefs.getString("history", null) ?: return emptyList()
        return try {
            val arr = JSONArray(raw)
            (0 until arr.length()).mapNotNull { arr.optJSONObject(it) }
        } catch (e: Exception) {
            emptyList()
        }
    }

    fun clearHistory() = prefs.edit().remove("history").apply()

    // ── recent searches, the original's `search_history` ─────────────────────

    fun recentSearches(): List<String> {
        val raw = prefs.getString("recent", null) ?: return emptyList()
        return try {
            val arr = JSONArray(raw)
            (0 until minOf(arr.length(), RECENT_SEARCH_CAP)).map { arr.optString(it) }
                .filter { it.isNotBlank() }
        } catch (e: Exception) {
            emptyList()
        }
    }

    fun addRecentSearch(q: String) {
        val q2 = q.trim()
        if (q2.length < 2) return
        val list = ArrayList(recentSearches().filter { !it.equals(q2, ignoreCase = true) })
        list.add(0, q2)
        val arr = JSONArray()
        for (s in list.take(RECENT_SEARCH_CAP)) arr.put(s)
        prefs.edit().putString("recent", arr.toString()).apply()
    }

    fun clearRecentSearches() = prefs.edit().remove("recent").apply()

    // ── what was waved off the wheel ─────────────────────────────────────────

    /** The release keys whose sleeve has been waved off the wheel. Kept across
     *  runs: the gesture is remembered, not forgotten at the next launch, so a
     *  record waved away does not come back tomorrow. */
    fun wavedAwayAlbums(): Set<Int> {
        val raw = prefs.getString("waved_away", null) ?: return emptySet()
        return try {
            val arr = JSONArray(raw)
            (0 until arr.length()).map { arr.optInt(it) }.toSet()
        } catch (e: Exception) {
            emptySet()
        }
    }

    fun waveAwayAlbum(key: Int) {
        val list = ArrayList(wavedAwayAlbums())
        if (!list.contains(key)) list.add(key)
        val arr = JSONArray()
        for (k in list.takeLast(WAVED_AWAY_CAP)) arr.put(k)
        prefs.edit().putString("waved_away", arr.toString()).apply()
    }

    /** Take a release back off the waved-away list, so a person can undo a
     *  swipe they did not mean. */
    fun unWaveAwayAlbum(key: Int) {
        val list = ArrayList(wavedAwayAlbums())
        if (list.remove(key)) {
            val arr = JSONArray()
            for (k in list) arr.put(k)
            prefs.edit().putString("waved_away", arr.toString()).apply()
        }
    }

    companion object {
        /** `SELECT * FROM search_history ORDER BY updated_time_at DESC LIMIT 150`. */
        const val RECENT_SEARCH_CAP = 150

        /** How many waved-away releases are remembered. Far more than a person
         *  will ever swipe in one sitting, and small enough to keep in prefs. */
        const val WAVED_AWAY_CAP = 300
    }
}
