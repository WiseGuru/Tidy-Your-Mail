package app.mailtidy.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.mailtidy.android.BuildConfig
import app.mailtidy.android.MailModel
import app.mailtidy.android.Screen
import app.mailtidy.android.engine.AccountView
import app.mailtidy.android.engine.MarkKind
import app.mailtidy.android.mayReadContacts

@Composable
fun SettingsScreen(model: MailModel) {
    val accounts by model.accounts.collectAsStateWithLifecycle()
    var leaving by remember { mutableStateOf<AccountView?>(null) }
    Frame("Settings", model) { padding ->
        Centered(padding) {
            LazyColumn(Modifier.fillMaxSize()) {
                item(key = "accounts") { Heading("Accounts") }
                items(accounts.orEmpty(), key = { it.id }) { account ->
                    AccountCard(
                        account,
                        { model.go(Screen.Connect(account.service, account.address)) },
                    ) { leaving = account }
                }
                item(key = "add") {
                    Button(
                        { model.go(Screen.Connect(null, "")) },
                        Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                    ) { Text("Add an account") }
                }
                item(key = "ai") { Heading("AI reading") }
                item(key = "ai now") { AiLine(model) }
                item(key = "people") { Heading("People") }
                item(key = "contacts") { ContactsLine(model) }
                item(key = "marked") {
                    ListItem(
                        headlineContent = { Text("Marked senders") },
                        modifier = Modifier.clickable { model.go(Screen.MarkedSenders) },
                        supportingContent = { Text("Who you marked as known, not a scam or not spam") },
                    )
                }
                item(key = "version") {
                    Hint("Mail Tidy ${BuildConfig.VERSION_NAME}. It checks for mail while it is open.")
                }
            }
        }
    }
    leaving?.let { account -> DisconnectDialog(account, model) { leaving = null } }
}

@Composable
private fun AiLine(model: MailModel) {
    val ai by remember { model.watch { ai() } }.collectAsStateWithLifecycle(null)
    val place = ai?.place
    ListItem(
        headlineContent = { Text(if (place == null) "Off" else "On") },
        modifier = Modifier.clickable { model.go(Screen.Ai) },
        supportingContent = {
            Text(if (place == null) "An AI model can sum up your mail" else "${ai?.model}, from ${nameOfPlace(place)}")
        },
    )
}

@Composable
private fun AccountCard(account: AccountView, onSignIn: () -> Unit, onDisconnect: () -> Unit) {
    val checked = account.checkedAt?.let { "Checked ${longDate(LocalContext.current, it)}" } ?: "Not checked yet"
    Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
        Text(
            account.address,
            Modifier.padding(start = 16.dp, end = 16.dp, top = 16.dp),
            style = MaterialTheme.typography.titleMedium,
        )
        Text(
            "${account.service.title}. $checked",
            Modifier.padding(horizontal = 16.dp),
            style = MaterialTheme.typography.bodyMedium,
        )
        account.problem?.let {
            Text(
                it,
                Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                MaterialTheme.colorScheme.error,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        Row(Modifier.padding(horizontal = 4.dp)) {
            TextButton(onSignIn) { Text("Sign in again") }
            TextButton(onDisconnect) { Text("Disconnect") }
        }
    }
}

@Composable
private fun DisconnectDialog(account: AccountView, model: MailModel, onClose: () -> Unit) = AlertDialog(
    onDismissRequest = onClose,
    title = { Text("Disconnect ${account.address}?") },
    text = {
        Text(
            "This deletes the account's mail and sign-in from this phone. Your mail stays at your mail service. " +
                "Changes that aren't there yet are lost. ${account.service.whereToRevoke}",
        )
    },
    confirmButton = {
        TextButton({
            onClose()
            model.press {
                model.mail.ask { disconnect(account.id) }
                model.say("Disconnected ${account.address}")
            }
        }) { Text("Disconnect") }
    },
    dismissButton = { TextButton(onClose) { Text("Cancel") } },
)

@Composable
private fun ContactsLine(model: MailModel) {
    val chosen by model.choices.useContacts.on.collectAsStateWithLifecycle()
    val request = contactsRequest(model)
    // The person can take the permission back in Android's settings.
    val on = chosen && mayReadContacts(LocalContext.current)
    ListItem(
        headlineContent = { Text("Use this phone's contacts") },
        modifier = Modifier.toggleable(on, role = Role.Switch) { if (it) request() else model.setContacts(false) },
        supportingContent = { Text("Their mail is listed first") },
        trailingContent = { Switch(on, onCheckedChange = null) },
    )
}

private val MarkKind.title: String
    get() = when (this) {
        MarkKind.KNOWN -> "Known"
        MarkKind.NOT_SCAM -> "Not a scam"
        MarkKind.NOT_SPAM -> "Not spam"
    }

@Composable
fun MarkedSendersScreen(model: MailModel) {
    val marked by remember { model.watch { markedSenders() } }.collectAsStateWithLifecycle(null)
    // The Rust side has no word for "a mark changed", so this list is asked for again by hand.
    var removed by remember { mutableStateOf(emptySet<String>()) }
    Frame("Marked senders", model) { padding ->
        Centered(padding) {
            val now = marked?.filter { it.kind.name + it.address !in removed } ?: return@Centered Waiting("Looking")
            LazyColumn(Modifier.fillMaxSize()) {
                if (now.isEmpty()) item(key = "none") { Hint("You haven't marked anyone.") }
                items(now, key = { it.kind.name + it.address }) { sender ->
                    ListItem(
                        headlineContent = { Text(sender.address) },
                        supportingContent = { Text(sender.kind.title) },
                        trailingContent = {
                            TextButton({
                                model.note("The app will judge ${sender.address} again") { unmarkSender(sender) }
                                removed = removed + (sender.kind.name + sender.address)
                            }) { Text("Remove") }
                        },
                    )
                }
            }
        }
    }
}
