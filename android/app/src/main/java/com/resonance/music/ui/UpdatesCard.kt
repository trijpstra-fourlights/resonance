package com.resonance.music.ui

import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings as AndroidSettings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.resonance.music.BUILD_VERSION
import com.resonance.music.update.GitHubReleases
import com.resonance.music.update.UpdatePhase
import com.resonance.music.update.UpdatePolicy
import com.resonance.music.update.Updater
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale
import java.util.TimeZone

/**
 * The Settings screen's "App updates" card: where the self-updater
 * (`update/Updater.kt`) stands, the "Dev builds" choice, the GitHub token the
 * private repository's releases are read with, and Android's "Install unknown
 * apps" permission when it is still missing.
 *
 * Opening Settings is itself one of the updater's doors; that call is made
 * once per visit by [SettingsScreen], not here — this card sits in a lazy list
 * and is composed again every time it scrolls back into view.
 */
@Composable
fun UpdatesCard(model: AppModel) {
    val context = LocalContext.current
    val updater = remember { Updater.get(context) }
    val status by updater.status.collectAsState()
    var tokenText by remember { mutableStateOf("") }
    var mayInstall by remember { mutableStateOf(updater.mayInstallPackages()) }
    // back from Android's own settings page: read the permission again
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { mayInstall = updater.mayInstallPackages() }

    CardBlock {
        Row(verticalAlignment = Alignment.CenterVertically) {
            SectionLabel("App updates")
            Spacer(Modifier.weight(1f))
            Text("this copy $BUILD_VERSION", color = Palette.accentSoft, fontSize = 11.sp)
        }
        Spacer(Modifier.height(4.dp))
        Text(
            "Resonance checks the repository's GitHub releases every four hours between 08:00 " +
                "and 22:00, and when this screen opens (at most once per quarter of an hour). " +
                "A newer APK downloads on Wi-Fi and is handed to Android's installer once the " +
                "music has been stopped a while.",
            color = Palette.textDim, fontSize = 11.sp, lineHeight = 16.sp
        )
        Spacer(Modifier.height(8.dp))

        if (status.line.isNotBlank()) {
            Text(
                status.line,
                color = if (status.phase == UpdatePhase.FAILED) Palette.text else Palette.accentSoft,
                fontSize = 12.sp, lineHeight = 17.sp
            )
        }
        val progress = status.progress
        if (status.phase == UpdatePhase.DOWNLOADING && progress != null) {
            Spacer(Modifier.height(6.dp))
            LinearProgressIndicator(
                progress = { progress },
                modifier = Modifier.fillMaxWidth(),
                color = Palette.accent,
                trackColor = Palette.line
            )
        }
        Text(
            whenLine(status.lastCheckAt),
            color = Palette.textDim, fontSize = 10.sp, lineHeight = 14.sp
        )

        val busy = status.phase == UpdatePhase.CHECKING ||
            status.phase == UpdatePhase.DOWNLOADING ||
            status.phase == UpdatePhase.INSTALLING
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            val available = status.available
            if (available != null && !busy) {
                TextButton(onClick = { updater.installNow() }) {
                    Text("Install $available", color = Palette.accentSoft, fontSize = 12.sp)
                }
            }
            TextButton(
                onClick = { updater.request(UpdatePolicy.Trigger.MANUAL) },
                enabled = !busy
            ) {
                Text("Check now", color = if (busy) Palette.textDim else Palette.accentSoft, fontSize = 12.sp)
            }
        }

        if (!mayInstall && Build.VERSION.SDK_INT >= 26) {
            Spacer(Modifier.height(4.dp))
            Text(
                "Android has not yet allowed Resonance to install apps. It asks the first time " +
                    "an update installs; it can also be allowed now.",
                color = Palette.textDim, fontSize = 11.sp, lineHeight = 16.sp
            )
            TextButton(onClick = {
                runCatching {
                    context.startActivity(
                        Intent(
                            AndroidSettings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                            Uri.parse("package:${context.packageName}")
                        )
                    )
                }.onFailure { model.notify("Android's settings page could not be opened") }
            }) {
                Text("Allow installing updates", color = Palette.accentSoft, fontSize = 12.sp)
            }
        }

        Spacer(Modifier.height(6.dp))
        SwitchRow(
            label = "Dev builds",
            hint = "On: the rolling dev build made from every merge counts as an update. " +
                "Off: only tagged releases do.",
            checked = status.includeDev,
            onChecked = { updater.setIncludeDev(it) }
        )

        Spacer(Modifier.height(8.dp))
        Text(
            if (status.hasToken) "A GitHub token is saved." else "No GitHub token is saved yet.",
            color = Palette.text, fontSize = 13.sp
        )
        Text(
            "The repository is private, so reading its releases needs a fine-grained token " +
                "with Contents: read on ${GitHubReleases.REPO}. It is kept encrypted on this " +
                "phone and only ever sent to api.github.com.",
            color = Palette.textDim, fontSize = 11.sp, lineHeight = 16.sp
        )
        Spacer(Modifier.height(6.dp))
        OutlinedTextField(
            value = tokenText,
            onValueChange = { tokenText = it },
            modifier = Modifier.fillMaxWidth(),
            label = { Text(if (status.hasToken) "Replace the token…" else "GitHub token", fontSize = 11.sp) },
            singleLine = true,
            visualTransformation = PasswordVisualTransformation(),
            keyboardOptions = KeyboardOptions(
                keyboardType = KeyboardType.Password,
                imeAction = ImeAction.Done
            )
        )
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            TextButton(onClick = {
                if (updater.saveToken(tokenText)) {
                    tokenText = ""
                    model.notify("Token saved; checking for updates")
                } else {
                    model.notify("That does not look like a token (empty, or with spaces in it)")
                }
            }) {
                Text("Save token", color = Palette.accentSoft, fontSize = 12.sp)
            }
            if (status.hasToken) {
                TextButton(onClick = {
                    updater.forgetToken()
                    model.notify("Token forgotten")
                }) {
                    Text("Forget token", color = Palette.textDim, fontSize = 12.sp)
                }
            }
        }
    }
}

/** "Last checked 14:05 · next automatic check after 18:05", the day named
 *  when it is not today. */
private fun whenLine(lastCheckAt: Long): String {
    val now = System.currentTimeMillis()
    val next = UpdatePolicy.nextDueAt(now, lastCheckAt, TimeZone.getDefault())
    val last = if (lastCheckAt > 0) "Last checked ${clock(lastCheckAt, now)}" else "Not checked yet"
    return "$last · next automatic check after ${clock(next, now)}"
}

private fun clock(atMs: Long, nowMs: Long): String {
    val a = Calendar.getInstance().apply { timeInMillis = atMs }
    val b = Calendar.getInstance().apply { timeInMillis = nowMs }
    val sameDay = a.get(Calendar.YEAR) == b.get(Calendar.YEAR) &&
        a.get(Calendar.DAY_OF_YEAR) == b.get(Calendar.DAY_OF_YEAR)
    val pattern = if (sameDay) "HH:mm" else "EEE HH:mm"
    return SimpleDateFormat(pattern, Locale.getDefault()).format(Date(atMs))
}
