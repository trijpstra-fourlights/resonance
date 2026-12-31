package com.resonance.music.data

import android.content.Context
import com.resonance.music.taste.ShelfTemplate
import com.resonance.music.taste.Tuning
import com.resonance.music.taste.starterTemplates
import org.json.JSONArray
import org.json.JSONObject

/**
 * The engine's own settings, and the named templates they may be saved as.
 *
 * Everything here is a person's own choice about how the suggestion engine
 * should behave: the stretch share, whether EPs are offered on the album shelf,
 * whether a new discovery on the *track* shelf is offered as the whole release
 * it came from, and the handful of engine weights. The set is kept beside the
 * saved sign-in, so it survives an update and a restart.
 *
 * A whole set can be given a **name** — a template — and several kept at once.
 * One tap switches between them, so a way of listening can be tried without
 * losing the one that was there. A template is also a plain JSON file when it is
 * written out ([exportBundle]): small enough to paste into a message or send to
 * another phone, and read back in with [importBundle]. That is what makes a
 * setting shareable — and the same shape the desktop build writes, so a
 * template made on one copy opens on the other.
 */
const val SETTINGS_SCHEMA = 1

/** Everything the app keeps about the engine: the settings in use right now,
 *  the name of the template they came from, and every template kept here. */
data class Settings(
    val tuning: Tuning = Tuning(),
    /** The name of the template currently applied, or empty for the defaults
     *  with nothing applied. */
    val active: String = "Balanced",
    val templates: List<ShelfTemplate> = starterTemplates(),
    /** Whether external music metadata enrichment (MusicBrainz & ListenBrainz)
     *  is enabled. Defaults ON (`true`); sends only artist names, track ISRCs,
     *  and release titles on unmetered/Wi-Fi networks (never Qobuz credentials
     *  or user identity). Turning it off removes `"musicbrainz"` and
     *  `"listenbrainz"` signals immediately. */
    val externalMetadata: Boolean = true
) {
    fun template(name: String): ShelfTemplate? = templates.firstOrNull { it.name == name }
}

class SettingsStore(private val prefs: android.content.SharedPreferences) {

    /** The usual door: the same file the rest of the app keeps its state in. */
    constructor(context: Context) : this(
        context.applicationContext.getSharedPreferences("resonance", Context.MODE_PRIVATE)
    )

    /** Reads what is kept here, or the defaults when there is none (or the file
     *  is unreadable). An older set is read for the fields it has and the rest
     *  defaulted, so a settings file never blocks an update. */
    fun load(): Settings {
        val raw = prefs.getString("settings", null)
        val parsed = raw?.let { runCatching { fromJson(JSONObject(it)) }.getOrNull() }
        if (parsed != null) return parsed
        // A copy that predates templates: it has one number, the stretch share.
        if (prefs.contains("exploration")) {
            val t = Tuning(explorationShare = prefs.getFloat("exploration", Tuning().explorationShare))
            return Settings(tuning = t, active = "")
        }
        return Settings()
    }

    fun save(s: Settings) {
        prefs.edit().putString("settings", toJson(s).toString()).apply()
    }

    // ── templates ────────────────────────────────────────────────────────────

    /** Apply a template by name: the engine's settings become its tuning. */
    fun apply(current: Settings, name: String): Settings {
        val t = current.template(name) ?: return current
        return current.copy(tuning = t.tuning, active = name)
    }

    /** Keep the settings in use right now under a name. An existing template of
     *  that name is replaced. */
    fun saveCurrentAs(current: Settings, name: String, note: String): Settings {
        val trimmed = name.trim()
        if (trimmed.isEmpty()) return current
        val fresh = ShelfTemplate(trimmed, note.trim(), current.tuning)
        val rest = current.templates.filterNot { it.name.equals(trimmed, ignoreCase = true) }
        return current.copy(templates = rest + fresh, active = trimmed)
    }

    fun remove(current: Settings, name: String): Settings =
        current.copy(
            templates = current.templates.filterNot { it.name == name },
            active = if (current.active == name) "" else current.active
        )

    // ── sharing ──────────────────────────────────────────────────────────────

    /** One template as the small JSON file that is handed to somebody else. It
     *  carries its own name and note, so the person receiving it sees what they
     *  are importing rather than a bare set of numbers. */
    fun exportBundle(tuning: Tuning, name: String, note: String): String =
        JSONObject()
            .put("schema", SETTINGS_SCHEMA)
            .put("app", "resonance")
            .put("name", name)
            .put("note", note)
            .put("tuning", tuningToJson(tuning))
            .toString(2)

    /** Reads a shared template back in. Returns the template, or a sentence
     *  saying what was wrong with the text. */
    fun importBundle(text: String): Result<ShelfTemplate> = runCatching {
        val o = JSONObject(text)
        val name = o.optString("name").trim().ifBlank { "Imported" }
        val tuning = tuningFromJson(o.optJSONObject("tuning") ?: o)
        ShelfTemplate(name, o.optString("note").trim(), tuning)
    }

    companion object {
        fun tuningToJson(t: Tuning): JSONObject = JSONObject()
            .put("exploration_share", t.explorationShare.toDouble())
            .put("already_played_penalty", t.alreadyPlayedPenalty.toDouble())
            .put("novelty_weight", t.noveltyWeight.toDouble())
            .put("diversity_weight", t.diversityWeight.toDouble())
            .put("upstream_track_bonus", t.upstreamTrackBonus.toDouble())
            .put("max_per_artist", t.maxPerArtist)
            .put("album_already_played_penalty", t.albumAlreadyPlayedPenalty.toDouble())
            .put("album_upstream_bonus", t.albumUpstreamBonus.toDouble())
            .put("max_albums_per_artist", t.maxAlbumsPerArtist)
            .put("include_eps_in_albums", t.includeEpsInAlbums)
            .put("album_level_new_discoveries", t.albumLevelNewDiscoveries)
            // 2026-12-14: the library cap and the flow, under the desktop's
            // own `taste::Tuning` names
            .put("library_share", t.libraryShare.toDouble())
            .put("flow", t.flow.toDouble())
            .put("known_artist_share", t.knownArtistShare.toDouble())

        /** The desktop build's own field names are used throughout, so a file
         *  written by either copy reads into the other. Anything missing keeps
         *  the default it would have had. */
        fun tuningFromJson(o: JSONObject): Tuning {
            val d = Tuning()
            fun f(key: String, fallback: Float): Float =
                if (o.has(key)) o.optDouble(key, fallback.toDouble()).toFloat() else fallback
            fun i(key: String, fallback: Int): Int =
                if (o.has(key)) o.optInt(key, fallback) else fallback
            fun b(key: String, fallback: Boolean): Boolean =
                if (o.has(key)) o.optBoolean(key, fallback) else fallback
            return Tuning(
                explorationShare = f("exploration_share", d.explorationShare).coerceIn(0f, 1f),
                alreadyPlayedPenalty = f("already_played_penalty", d.alreadyPlayedPenalty).coerceIn(0f, 1f),
                noveltyWeight = f("novelty_weight", d.noveltyWeight).coerceIn(0f, 1f),
                diversityWeight = f("diversity_weight", d.diversityWeight).coerceIn(0f, 1f),
                upstreamTrackBonus = f("upstream_track_bonus", d.upstreamTrackBonus).coerceIn(0f, 1f),
                maxPerArtist = i("max_per_artist", d.maxPerArtist).coerceIn(0, 10),
                albumAlreadyPlayedPenalty = f(
                    "album_already_played_penalty", d.albumAlreadyPlayedPenalty
                ).coerceIn(0f, 1f),
                albumUpstreamBonus = f("album_upstream_bonus", d.albumUpstreamBonus).coerceIn(0f, 1f),
                maxAlbumsPerArtist = i("max_albums_per_artist", d.maxAlbumsPerArtist).coerceIn(0, 10),
                includeEpsInAlbums = b("include_eps_in_albums", d.includeEpsInAlbums),
                albumLevelNewDiscoveries = b(
                    "album_level_new_discoveries", d.albumLevelNewDiscoveries
                ),
                // a file written before 2026-12-14 has neither: the defaults
                libraryShare = f("library_share", d.libraryShare).coerceIn(0f, 1f),
                flow = f("flow", d.flow).coerceIn(0f, 1f),
                knownArtistShare = f("known_artist_share", d.knownArtistShare).coerceIn(0f, 1f)
            )
        }

        fun toJson(s: Settings): JSONObject {
            val arr = JSONArray()
            for (t in s.templates) {
                arr.put(
                    JSONObject()
                        .put("name", t.name)
                        .put("note", t.note)
                        .put("tuning", tuningToJson(t.tuning))
                )
            }
            return JSONObject()
                .put("schema", SETTINGS_SCHEMA)
                .put("app", "resonance")
                .put("active", s.active)
                .put("tuning", tuningToJson(s.tuning))
                .put("templates", arr)
                .put("external_metadata", s.externalMetadata)
        }

        fun fromJson(o: JSONObject): Settings {
            val templates = ArrayList<ShelfTemplate>()
            val arr = o.optJSONArray("templates")
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    val t = arr.optJSONObject(i) ?: continue
                    val name = t.optString("name").trim()
                    if (name.isEmpty()) continue
                    templates.add(
                        ShelfTemplate(
                            name,
                            t.optString("note").trim(),
                            tuningFromJson(t.optJSONObject("tuning") ?: JSONObject())
                        )
                    )
                }
            }
            return Settings(
                tuning = tuningFromJson(o.optJSONObject("tuning") ?: JSONObject()),
                active = o.optString("active"),
                templates = if (templates.isEmpty()) starterTemplates() else templates,
                externalMetadata = if (o.has("external_metadata")) o.optBoolean("external_metadata", true) else true
            )
        }
    }
}
