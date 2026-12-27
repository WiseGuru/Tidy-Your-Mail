package app.mailtidy.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.mailtidy.android.MailModel
import app.mailtidy.android.Screen
import app.mailtidy.android.engine.Row as MailRow

private const val MOST = 200u

@Composable
fun SearchScreen(model: MailModel) {
    var words by rememberSaveable { mutableStateOf("") }
    val accounts by model.accounts.collectAsStateWithLifecycle()
    val focus = LocalFocusManager.current
    val here by remember(words) { model.watch { if (words.isBlank()) emptyList() else search(words, MOST) } }
        .collectAsStateWithLifecycle(emptyList())
    var there by remember(words) { mutableStateOf<List<MailRow>?>(null) }
    var asking by remember(words) { mutableStateOf(false) }
    val askServices = {
        asking = true
        focus.clearFocus()
        val wanted = words
        model.press {
            try {
                val found = accounts.orEmpty().flatMap { account ->
                    model.mail.ask { searchService(account.id, wanted) }
                }
                if (wanted == words) there = found
            } finally {
                if (wanted == words) asking = false
            }
        }
    }
    Frame("Search", model) { padding ->
        Centered(padding) {
            Column {
                OutlinedTextField(
                    words,
                    { words = it.take(MAX_WORDS) },
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                    label = { Text("Words to look for") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    keyboardActions = KeyboardActions(onSearch = { focus.clearFocus() }),
                )
                if (words.isNotBlank()) Found(model, here, there, asking, askServices)
            }
        }
    }
}

@Composable
private fun Found(model: MailModel, here: List<MailRow>, there: List<MailRow>?, asking: Boolean, onAsk: () -> Unit) {
    val accounts by model.accounts.collectAsStateWithLifecycle()
    val names = nameOf(accounts.orEmpty())
    val open = { row: MailRow -> model.go(Screen.Message(row.account, row.id, null)) }
    val known = here.map { it.account to it.id }.toSet()
    val more = there?.filter { it.account to it.id !in known }
    LazyColumn(Modifier.fillMaxSize()) {
        if (here.isEmpty()) item(key = "none") { Hint("Nothing on this phone has these words.") }
        mail(here, "here", names, open)
        item(key = "ask") {
            when {
                asking -> Hint("Asking your mail service")
                more == null -> TextButton(onAsk) { Text("Search all your mail at your mail service") }
                more.isEmpty() -> Hint("Your mail service found nothing else.")
                else -> Heading("Found at your mail service")
            }
        }
        mail(more.orEmpty(), "there", names, open)
    }
}

private const val MAX_WORDS = 200
