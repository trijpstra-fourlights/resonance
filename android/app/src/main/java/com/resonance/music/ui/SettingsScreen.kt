package com.resonance.music.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.resonance.music.taste.MAX_EXPLORATION
import com.resonance.music.taste.RATING_CEILING
import com.resonance.music.taste.Tuning
import com.resonance.music.taste.summarize
import com.resonance.music.update.UpdatePolicy
import com.resonance.music.update.Updater

/**
 * The engine's own settings, and the named templates they can be kept as.
 *
 * This screen is about the app, not the account, so it opens with nobody signed
 * in. Every knob the suggestion engine has is here, a template can be switched
 * between, saved under a name and deleted, and a template can be written to a
 * file and read back — handed to somebody else, or carried to another phone.
 * The desktop build keeps the same set in `settings.json`, so a template made
 * on one copy opens on the other.
 *
 * The last card is the phone's own updates (`UpdatesCard`, `update/Updater.kt`):
 * opening this screen is one of the times the app asks GitHub for a newer build.
 */
@Composable
fun SettingsScreen(model: AppModel, onBack: () -> Unit) {
    // read the version so applying a template, saving one or deleting one is on
    // screen at once: the settings themselves live in the store, not in state
    @Suppress("UNUSED_EXPRESSION") model.version
    val settings = model.settings
    val tuning = settings.tuning
    var newName by remember { mutableStateOf("") }
    var newNote by remember { mutableStateOf("") }
    var pasted by remember { mutableStateOf("") }
    val context = LocalContext.current

    // The template whose "Delete" was pressed: its "Delete template?" question
    // is open. Nothing is removed until the question's own Delete is pressed;
    // a template gone some other way (read over by an import, say) puts the
    // question away without a word.
    var askDelete by rememberSaveable { mutableStateOf<String?>(null) }
    askDelete?.let { name ->
        if (settings.template(name) == null) {
            askDelete = null
        } else {
            TemplateDeleteDialog(
                name = name,
                active = name == settings.active,
                onConfirm = {
                    askDelete = null
                    model.deleteTemplate(name)
                },
                onDismiss = { askDelete = null }
            )
        }
    }

    // Opening Settings is one of the self-updater's doors (update/Updater.kt):
    // once per visit, and the updater's own debounce keeps a screen opened and
    // closed in a row from asking GitHub more than once per quarter of an hour.
    LaunchedEffect(Unit) { Updater.get(context).request(UpdatePolicy.Trigger.SETTINGS_OPENED) }

    // Share a template out: the system asks where to put it, then the text is
    // written there. Nothing leaves the phone until the person picks a place.
    val exportLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/json")
    ) { uri ->
        val text = model.pendingExport
        if (uri != null && text != null) {
            runCatching {
                context.contentResolver.openOutputStream(uri)?.use { it.write(text.toByteArray()) }
            }.onSuccess { model.notify("Template written to the file you chose") }
                .onFailure { model.notify("Could not write that file: ${it.message}") }
        }
        model.pendingExport = null
    }

    val importLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.OpenDocument()
    ) { uri ->
        if (uri != null) {
            val text = runCatching {
                context.contentResolver.openInputStream(uri)?.use { it.readBytes().decodeToString() }
            }.getOrNull()
            if (text == null) model.notify("Could not read that file") else model.importTemplate(text)
        }
    }

    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(
            start = Spacing.screen, end = Spacing.screen, bottom = Spacing.screen
        )
    ) {
        item {
            // the way back and the screen's name, in the bar every screen
            // reached from somewhere else shares, at the top edge as there
            BackTopBar("Settings", onBack = onBack, modifier = Modifier.bleed(Spacing.screen))
            Spacer(Modifier.height(6.dp))
            ScreenTitle("Suggestions")
            Spacer(Modifier.height(6.dp))
            Text(
                "The suggestion engine's own settings. Nothing here is about the account, so it " +
                    "works signed out; whichever way of listening you last chose is kept and used " +
                    "for the next batch.",
                color = Palette.textDim, fontSize = 14.sp, lineHeight = 20.sp
            )
            Spacer(Modifier.height(14.dp))
        }

        // ── templates ────────────────────────────────────────────────────────
        item {
            CardBlock {
                SectionHeader("Templates") {
                    Text(
                        if (settings.active.isBlank()) "nothing applied" else "using ${settings.active}",
                        color = Palette.accentSoft, fontSize = 12.sp
                    )
                }
                Spacer(Modifier.height(4.dp))
                Text(
                    "A whole way of listening under a name. Tap one to apply it, or keep the " +
                        "settings you have now as your own.",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
                Spacer(Modifier.height(8.dp))
                for (t in settings.templates) {
                    val active = t.name == settings.active
                    Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(
                                t.name,
                                color = if (active) Palette.accentSoft else Palette.text,
                                fontSize = 16.sp,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal
                            )
                            if (active) {
                                Spacer(Modifier.width(6.dp))
                                Text("in use", color = Palette.accentSoft, fontSize = 12.sp)
                            }
                        }
                        if (t.note.isNotBlank()) {
                            Text(
                                t.note,
                                color = Palette.textDim, fontSize = 13.sp, lineHeight = 18.sp
                            )
                        }
                        Text(
                            summarize(t),
                            color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            TextButton(onClick = { model.applyTemplate(t.name) }) {
                                Text(
                                    if (active) "Applied" else "Use",
                                    color = Palette.accentSoft, fontSize = 14.sp
                                )
                            }
                            TextButton(onClick = { model.exportTemplate(t.name) }) {
                                Text("Share", color = Palette.textDim, fontSize = 14.sp)
                            }
                            // Delete throws a hand-made set of knobs away, so it
                            // reads as that: the danger red of "Clear play queue",
                            // a step further from Share than Share is from Use,
                            // and it asks first ([TemplateDeleteDialog]).
                            Spacer(Modifier.width(16.dp))
                            TextButton(
                                onClick = { askDelete = t.name },
                                modifier = Modifier.semantics { contentDescription = "Delete template ${t.name}" }
                            ) {
                                Text("Delete", color = Palette.danger, fontSize = 14.sp)
                            }
                        }
                    }
                }
                Spacer(Modifier.height(10.dp))
                OutlinedTextField(
                    value = newName,
                    onValueChange = { newName = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("Keep these settings as…", fontSize = 14.sp) },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done)
                )
                Spacer(Modifier.height(6.dp))
                OutlinedTextField(
                    value = newNote,
                    onValueChange = { newNote = it },
                    modifier = Modifier.fillMaxWidth(),
                    label = { Text("A sentence about it (optional)", fontSize = 14.sp) },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done)
                )
                Spacer(Modifier.height(6.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = {
                        if (model.saveCurrentAs(newName, newNote)) {
                            newName = ""
                            newNote = ""
                        }
                    }) {
                        Text("Save as a template", color = Palette.accentSoft, fontSize = 14.sp)
                    }
                }
            }
            Spacer(Modifier.height(12.dp))
        }

        // ── the knobs ────────────────────────────────────────────────────────
        item {
            CardBlock {
                SectionLabel("The knobs")
                Spacer(Modifier.height(8.dp))
                for (knob in Tuning.KNOBS) {
                    val value = knob.get(tuning)
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(knob.label, color = Palette.text, fontSize = 14.sp, modifier = Modifier.weight(1f))
                        Text(
                            "%.2f".format(value),
                            color = Palette.accentSoft, fontSize = 14.sp,
                            fontWeight = FontWeight.SemiBold
                        )
                    }
                    // named after its knob, so a screen reader says which one it moves
                    Slider(
                        value = value,
                        onValueChange = { v -> model.setTuning(knob.set(tuning, v)) },
                        valueRange = knob.range,
                        modifier = Modifier.semantics { contentDescription = knob.label },
                        colors = sliderColors()
                    )
                }
                Spacer(Modifier.height(4.dp))
                Stepper(
                    label = "Tracks per artist at most",
                    value = "${tuning.maxPerArtist}",
                    onMinus = { model.setTuning(tuning.copy(maxPerArtist = (tuning.maxPerArtist - 1).coerceAtLeast(0))) },
                    onPlus = { model.setTuning(tuning.copy(maxPerArtist = (tuning.maxPerArtist + 1).coerceAtMost(10))) }
                )
                Stepper(
                    label = "Releases per artist at most",
                    value = "${tuning.maxAlbumsPerArtist}",
                    onMinus = { model.setTuning(tuning.copy(maxAlbumsPerArtist = (tuning.maxAlbumsPerArtist - 1).coerceAtLeast(0))) },
                    onPlus = { model.setTuning(tuning.copy(maxAlbumsPerArtist = (tuning.maxAlbumsPerArtist + 1).coerceAtMost(10))) }
                )
                Spacer(Modifier.height(6.dp))
                SwitchRow(
                    label = "Offer EPs on the album shelf",
                    hint = "Off: the shelf is albums only. Qobuz's own release kind decides — " +
                        "a single is never offered either way.",
                    checked = tuning.includeEpsInAlbums,
                    onChecked = { model.setTuning(tuning.copy(includeEpsInAlbums = it)) }
                )
                SwitchRow(
                    label = "Whole releases for new discoveries",
                    hint = "On: a new-discovery pick on the track shelf is offered as the whole " +
                        "release it came from, so one suggestion is an hour of listening rather " +
                        "than a single song. A track you already hold stays a track.",
                    checked = tuning.albumLevelNewDiscoveries,
                    onChecked = { model.setTuning(tuning.copy(albumLevelNewDiscoveries = it)) }
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    "Rarity weighting cannot be turned off: a taste few records share always " +
                        "counts more than a common one.",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
                TechnicalDetails(topic = "rarity and fatigue") {
                    Text(
                        ("Fatigue subtracts the original app's own item rating (out of %.0f) and the " +
                            "stretch share caps at %.0f%%.").format(RATING_CEILING, MAX_EXPLORATION * 100),
                        color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                    )
                }
            }
            Spacer(Modifier.height(12.dp))
        }

        // ── discovery sources (MusicBrainz & ListenBrainz) ───────────────────
        item {
            CardBlock {
                SectionLabel("Discovery sources")
                Spacer(Modifier.height(6.dp))
                SwitchRow(
                    label = "External music metadata (MusicBrainz & ListenBrainz)",
                    hint = "On by default. Trickles artist names, track ISRCs, and release titles " +
                        "on Wi-Fi only (never Qobuz credentials or user identity) in small cached " +
                        "batches for community tags, band connections, and co-listen discovery. " +
                        "Turning this off stops requests and removes those signals immediately.",
                    checked = settings.externalMetadata,
                    onChecked = { model.setExternalMetadata(it) }
                )
            }
            Spacer(Modifier.height(12.dp))
        }

        // ── sharing ──────────────────────────────────────────────────────────
        item {
            CardBlock {
                SectionLabel("Hand a setting to somebody else")
                Spacer(Modifier.height(6.dp))
                Text(
                    "A template is a small JSON file — small enough to paste into a message. " +
                        "The desktop build writes and reads the same shape.",
                    color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp
                )
                Spacer(Modifier.height(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = {
                        model.pendingExport = model.templateText(settings.active)
                        exportLauncher.launch("resonance-template.json")
                    }) {
                        Text("Export a file", color = Palette.accentSoft, fontSize = 14.sp)
                    }
                    TextButton(onClick = { importLauncher.launch(arrayOf("application/json", "text/plain", "*/*")) }) {
                        Text("Import a file", color = Palette.accentSoft, fontSize = 14.sp)
                    }
                }
                Spacer(Modifier.height(6.dp))
                OutlinedTextField(
                    value = pasted,
                    onValueChange = { pasted = it },
                    modifier = Modifier.fillMaxWidth().height(120.dp),
                    label = { Text("…or paste a template here", fontSize = 14.sp) }
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(onClick = {
                        if (model.importTemplate(pasted)) pasted = ""
                    }) {
                        Text("Read it in", color = Palette.accentSoft, fontSize = 14.sp)
                    }
                    TextButton(onClick = { pasted = model.templateText(settings.active) }) {
                        Text("Show the JSON here", color = Palette.textDim, fontSize = 14.sp)
                    }
                }
            }
            Spacer(Modifier.height(12.dp))
        }

        // ── the app's own updates ────────────────────────────────────────────
        item {
            UpdatesCard(model)
            Spacer(Modifier.height(60.dp))
        }
    }
}

/**
 * A whole number with a way down and a way up. The "−" and "+" are each a full
 * [MinTouchTarget] and are announced as "Fewer: <label>" / "More: <label>", so
 * a screen reader says which number they change rather than "minus".
 */
@Composable
internal fun Stepper(
    label: String,
    value: String,
    onMinus: () -> Unit,
    onPlus: () -> Unit
) {
    Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, color = Palette.text, fontSize = 14.sp, modifier = Modifier.weight(1f))
        StepButton("−", "Fewer: $label", onMinus)
        Text(
            value,
            color = Palette.text, fontSize = 16.sp, fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center,
            modifier = Modifier.widthIn(min = 24.dp)
        )
        StepButton("+", "More: $label", onPlus)
    }
}

@Composable
private fun StepButton(glyph: String, description: String, onClick: () -> Unit) {
    Box(
        Modifier
            .size(MinTouchTarget)
            .clip(CircleShape)
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = description },
        contentAlignment = Alignment.Center
    ) {
        Text(glyph, color = Palette.accentSoft, fontSize = 20.sp, modifier = Modifier.clearAndSetSemantics { })
    }
}

/**
 * An on/off setting: its name, a line on what each side does, and the switch.
 * The whole row is the switch — a tap on the words flips it as well — and a
 * screen reader hears the name, the line and the state as one control.
 */
@Composable
internal fun SwitchRow(
    label: String,
    hint: String,
    checked: Boolean,
    onChecked: (Boolean) -> Unit
) {
    Row(
        Modifier
            .fillMaxWidth()
            .heightIn(min = MinTouchTarget)
            .toggleable(value = checked, role = Role.Switch, onValueChange = onChecked)
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.Top
    ) {
        Column(Modifier.weight(1f)) {
            Text(label, color = Palette.text, fontSize = 14.sp)
            Text(hint, color = Palette.textDim, fontSize = 12.sp, lineHeight = 17.sp)
        }
        Spacer(Modifier.width(8.dp))
        Switch(
            checked = checked,
            onCheckedChange = null,
            colors = SwitchDefaults.colors(
                checkedThumbColor = Palette.background,
                checkedTrackColor = Palette.accent
            )
        )
    }
}

/**
 * Asked before a template is deleted, in the shape of the queue's own question
 * ([ClearQueueDialog]): the person decided "Clear queue" must ask first, and a
 * template is the same kind of loss — a hand-made set of knobs, gone with one
 * slip of the thumb next to "Share", with no undo. The line under the title
 * says what goes and what stays: the template's name and its settings leave
 * the list, while the settings in use right now are not touched (deleting the
 * one in use only leaves them unnamed). Cancel, Back and a tap outside all
 * leave every template as it was; only "Delete", in the danger red, removes it.
 */
@Composable
fun TemplateDeleteDialog(name: String, active: Boolean, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    val body = if (active) {
        "It goes from your list and can't be brought back. You keep listening the way you " +
            "do now; those settings just lose their name."
    } else {
        "It goes from your list and can't be brought back, unless you kept a shared copy."
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = Palette.surface,
        titleContentColor = Palette.text,
        textContentColor = Palette.textDim,
        title = { Text("Delete template \"$name\"?") },
        text = { Text(body, fontSize = 14.sp, lineHeight = 20.sp) },
        confirmButton = {
            TextButton(onClick = onConfirm, modifier = Modifier.heightIn(min = MinTouchTarget)) {
                Text("Delete", color = Palette.danger, fontWeight = FontWeight.Medium)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss, modifier = Modifier.heightIn(min = MinTouchTarget)) {
                Text("Cancel", color = Palette.text)
            }
        }
    )
}
