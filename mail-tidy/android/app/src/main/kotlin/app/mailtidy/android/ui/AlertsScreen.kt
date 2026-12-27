package app.mailtidy.android.ui

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Card
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.mailtidy.android.MailModel

@Composable
fun AlertsScreen(model: MailModel) {
    val alerts by model.alerts.collectAsStateWithLifecycle()
    Frame("Alerts", model) { padding ->
        Centered(padding) {
            val now = alerts ?: return@Centered Waiting("Looking")
            LazyColumn(Modifier.fillMaxSize()) {
                if (now.notes.isEmpty() && now.notDone.isEmpty() && now.waiting == 0u) {
                    item(key = "none") { Hint("Nothing needs your attention.") }
                }
                if (now.waiting > 0u) {
                    item(key = "waiting") {
                        Notice(
                            "${count(now.waiting.toInt(), "change")} not yet at your mail service.",
                            "Try now",
                        ) { model.mail.checkAll(aloud = true) }
                    }
                }
                items(now.notDone, key = { it.number }) { failed ->
                    val subject = failed.subject.ifBlank { "A message" }
                    Notice("$subject: ${failed.reason}", "OK", careful()) {
                        model.press { model.mail.ask { dismiss(failed.number) } }
                    }
                }
                items(now.notes) { note ->
                    Card(
                        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
                    ) { Text(note, Modifier.padding(16.dp)) }
                }
            }
        }
    }
}
