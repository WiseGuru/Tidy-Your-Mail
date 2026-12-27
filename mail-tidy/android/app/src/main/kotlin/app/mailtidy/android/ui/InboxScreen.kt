package app.mailtidy.android.ui

import android.Manifest
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardColors
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.mailtidy.android.Mail
import app.mailtidy.android.MailModel
import app.mailtidy.android.Screen
import app.mailtidy.android.engine.AccountView
import app.mailtidy.android.engine.FolderKind
import app.mailtidy.android.engine.GroupName
import app.mailtidy.android.engine.Inbox
import app.mailtidy.android.engine.Row as MailRow

/** For each group, before Show all. */
private const val FEW = 30u

/** More than anyone scrolls through. */
private const val MANY = 2_000u

@Composable
fun InboxScreen(model: MailModel) {
    val accounts by model.accounts.collectAsStateWithLifecycle()
    val broken by model.broken.collectAsStateWithLifecycle()
    val byDate by model.choices.byDate.on.collectAsStateWithLifecycle()
    val inbox by remember(byDate) { model.watch { inbox(if (byDate) MANY else FEW) } }.collectAsStateWithLifecycle(null)
    val connected = accounts?.isNotEmpty() == true
    Frame(
        "Inbox",
        model,
        actions = {
            if (connected) TextButton({ model.choices.byDate.set(!byDate) }) {
                Text(if (byDate) "Show groups" else "Show by date")
            }
        },
    ) { padding ->
        Centered(padding) {
            val now = inbox
            when {
                accounts?.isEmpty() == true -> Welcome { model.go(Screen.Connect(null, "")) }
                now != null -> InboxList(model, now, accounts.orEmpty(), byDate)
                broken != null -> Hint(broken.orEmpty())
                else -> Waiting("Opening your mail")
            }
        }
    }
}

@Composable
private fun Welcome(onConnect: () -> Unit) = Column(
    Modifier.fillMaxSize().padding(32.dp),
    verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
    horizontalAlignment = Alignment.CenterHorizontally,
) {
    Text("Mail Tidy", style = MaterialTheme.typography.headlineMedium)
    Text(
        "It sorts your mail by who it's from and what needs you, and points out possible scams. Your mail stays " +
            "on this phone and at your mail service.",
        textAlign = TextAlign.Center,
    )
    Button(onConnect) { Text("Connect your mail") }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun InboxList(model: MailModel, inbox: Inbox, accounts: List<AccountView>, byDate: Boolean) {
    val progress by model.mail.progress.collectAsStateWithLifecycle()
    val asked by model.choices.askedForContacts.on.collectAsStateWithLifecycle()
    val askedForAi by model.choices.askedForAi.on.collectAsStateWithLifecycle()
    val open = { row: MailRow -> model.go(Screen.Message(row.account, row.id, FolderKind.INBOX)) }
    val names = remember(accounts) { nameOf(accounts) }
    // The line about progress says that it goes on, so the circle goes as soon as the finger does.
    PullToRefreshBox(isRefreshing = false, onRefresh = { model.mail.checkAll(aloud = true) }) {
        LazyColumn(Modifier.fillMaxSize()) {
            // Checking mail comes before what follows it.
            (progress.filterKeys { it != Mail.AI }.values.firstOrNull() ?: progress[Mail.AI])?.let { now ->
                val stop = if (now == progress[Mail.AI]) model.mail::stopAi else null
                item(key = "progress") { ProgressLine(now.what, now.done, now.of, stop) }
            }
            accounts.filter { it.needsSignIn }.forEach { account ->
                item(key = "sign in ${account.id}") {
                    Notice("Sign in to ${account.address} again to see new mail.", "Sign in") {
                        model.go(Screen.Connect(account.service, account.address))
                    }
                }
            }
            // One question at a time.
            if (!asked) {
                item(key = "contacts") { AskForContacts(model) }
            } else if (!askedForAi) {
                item(key = "ai") { OfferAi({ model.go(Screen.Ai) }) { model.choices.askedForAi.set(true) } }
            }
            warnings(inbox, model::go)
            if (byDate) {
                val all = (inbox.sections.flatMap { it.rows } + inbox.new).sortedByDescending { it.receivedAt }
                mail(all, "all", names, open)
            } else {
                groups(inbox, names, open, model::go)
            }
            if (inbox.later.isNotEmpty()) {
                item(key = "later") {
                    TextButton({ model.go(Screen.Later) }) { Text("Later: ${count(inbox.later.size, "message")}") }
                }
            }
            if (inbox.sections.isEmpty() && inbox.new.isEmpty()) {
                item(key = "empty") { Hint("No mail in your inbox. Pull down to check for new mail.") }
            }
        }
    }
}

/** The account's address, where there are several and a list mixes them. */
fun nameOf(accounts: List<AccountView>): (MailRow) -> String? {
    val names = accounts.associate { it.id to it.address }
    return { row -> if (names.size > 1) names[row.account] else null }
}

private fun LazyListScope.warnings(inbox: Inbox, go: (Screen) -> Unit) {
    for (section in listOf(inbox.possibleScams, inbox.likelySpam)) {
        val total = section.total.toInt()
        if (total == 0) continue
        item(key = "warning ${section.group}") {
            val scams = section.group == GroupName.POSSIBLE_SCAMS
            val spam = if (total == 1) "1 that looks like spam" else "$total that look like spam"
            val text = if (scams) count(total, "possible scam") else spam
            Notice(text, "Look", if (scams) alarming() else careful()) { go(Screen.Group(section.group)) }
        }
    }
}

private fun LazyListScope.groups(
    inbox: Inbox,
    names: (MailRow) -> String?,
    open: (MailRow) -> Unit,
    go: (Screen) -> Unit,
) {
    if (inbox.new.isNotEmpty()) {
        item(key = "heading new") { Heading("Not sorted yet") }
        mail(inbox.new, "new", names, open)
    }
    for (section in inbox.sections) {
        val unread = if (section.unread > 0u) " (${section.unread} unread)" else ""
        val key = "${section.group} ${section.topic.orEmpty()}"
        item(key = "heading $key") { Heading((section.topic ?: section.group.title) + unread) }
        mail(section.rows, key, names, open)
        if (section.total.toInt() > section.rows.size) {
            item(key = "all $key") {
                TextButton({ go(Screen.Group(section.group, section.topic)) }) {
                    Text("Show all ${"%,d".format(section.total.toInt())}")
                }
            }
        }
    }
}

@Composable
private fun ProgressLine(what: String, done: Int, of: Int, onStop: (() -> Unit)?) = Column(
    Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
) {
    val known = of > 0
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            if (known) "$what: ${"%,d".format(done)} of ${"%,d".format(of)}" else what,
            Modifier.weight(1f),
            style = MaterialTheme.typography.labelLarge,
        )
        onStop?.let { TextButton(it) { Text("Stop") } }
    }
    val line = Modifier.fillMaxWidth().padding(top = 4.dp)
    if (known) LinearProgressIndicator({ done.toFloat() / of }, line) else LinearProgressIndicator(line)
}

@Composable
fun alarming() = CardDefaults.cardColors(
    MaterialTheme.colorScheme.errorContainer,
    MaterialTheme.colorScheme.onErrorContainer,
)

@Composable
fun careful() = CardDefaults.cardColors(
    MaterialTheme.colorScheme.tertiaryContainer,
    MaterialTheme.colorScheme.onTertiaryContainer,
)

@Composable
fun Notice(text: String, button: String, colors: CardColors = CardDefaults.cardColors(), onPress: () -> Unit) {
    Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), colors = colors) {
        Row(Modifier.padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(text, Modifier.weight(1f).padding(vertical = 12.dp), style = MaterialTheme.typography.titleSmall)
            TextButton(onPress) { Text(button) }
        }
    }
}

/** Asks Android for the permission, and tells the app what the person said. */
@Composable
fun contactsRequest(model: MailModel): () -> Unit {
    val request = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission(), model::setContacts)
    return { request.launch(Manifest.permission.READ_CONTACTS) }
}

@Composable
private fun AskForContacts(model: MailModel) {
    Question(
        "Use this phone's contacts?",
        "Mail from people in your address book is then listed first. The addresses stay on this phone.",
        "Not now" to { model.choices.askedForContacts.set(true) },
        "Use contacts" to contactsRequest(model),
    )
}

/** A card with two answers, each with what it does. */
@Composable
fun Question(title: String, text: String, no: Pair<String, () -> Unit>, yes: Pair<String, () -> Unit>) {
    Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp)) {
        Column(Modifier.padding(start = 16.dp, top = 12.dp, end = 4.dp)) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            Text(text, Modifier.padding(end = 12.dp), style = MaterialTheme.typography.bodyMedium)
            Row(Modifier.align(Alignment.End)) {
                listOf(no, yes).forEach { (label, press) -> TextButton(press) { Text(label) } }
            }
        }
    }
}

@Composable
fun GroupScreen(model: MailModel, group: GroupName, topic: String?) {
    val section by remember {
        model.watch {
            val inbox = inbox(MANY)
            val sections = inbox.sections + inbox.possibleScams + inbox.likelySpam
            sections.find { it.group == group && it.topic == topic }?.rows.orEmpty()
        }
    }.collectAsStateWithLifecycle(null)
    MailScreen(model, topic ?: group.title, section, group.advice, "Nothing here any more.")
}

@Composable
fun LaterScreen(model: MailModel) {
    val rows by remember { model.watch { inbox(0u).later } }.collectAsStateWithLifecycle(null)
    MailScreen(model, "Later", rows, "These come back to your inbox tomorrow.", "Nothing here any more.")
}

@Composable
private fun MailScreen(model: MailModel, title: String, rows: List<MailRow>?, about: String?, empty: String) {
    val accounts by model.accounts.collectAsStateWithLifecycle()
    Frame(title, model) { padding ->
        Centered(padding) {
            if (rows == null) {
                Waiting("Opening your mail")
            } else {
                LazyColumn(Modifier.fillMaxSize()) {
                    val about = if (rows.isEmpty()) empty else about
                    about?.let { item(key = "about") { Hint(it) } }
                    mail(rows, "list", nameOf(accounts.orEmpty())) {
                        model.go(Screen.Message(it.account, it.id, FolderKind.INBOX))
                    }
                }
            }
        }
    }
}
