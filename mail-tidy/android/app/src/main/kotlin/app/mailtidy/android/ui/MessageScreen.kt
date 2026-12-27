package app.mailtidy.android.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import app.mailtidy.android.MailModel
import app.mailtidy.android.R
import app.mailtidy.android.Screen
import app.mailtidy.android.engine.Action
import app.mailtidy.android.engine.AiNote
import app.mailtidy.android.engine.Attachment
import app.mailtidy.android.engine.Engine
import app.mailtidy.android.engine.Failure
import app.mailtidy.android.engine.FolderKind
import app.mailtidy.android.engine.GroupName
import app.mailtidy.android.engine.Link
import app.mailtidy.android.engine.Opened
import app.mailtidy.android.plainFileName
import app.mailtidy.android.reason
import app.mailtidy.android.engine.Row as MailRow

private val Opened.isSuspected get() = row.group == GroupName.POSSIBLE_SCAMS

@Composable
fun MessageScreen(model: MailModel, screen: Screen.Message) {
    var opened by remember { mutableStateOf<Opened?>(null) }
    var pictures by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    // Goes up to read the message again, after something that changes how it is shown.
    var turn by remember { mutableIntStateOf(0) }
    LaunchedEffect(turn, pictures) {
        problem = null
        try {
            opened = model.mail.ask {
                if (pictures) openWithPictures(screen.account, screen.id) else open(screen.account, screen.id)
            }
        } catch (why: Failure) {
            problem = why.reason
        }
    }
    val now = opened
    Frame("", model, actions = { if (now != null) Buttons(model, screen, now) { turn++ } }) { padding ->
        Centered(padding) {
            when {
                problem != null -> Column {
                    Hint(problem.orEmpty())
                    TextButton({ turn++ }, Modifier.padding(horizontal = 4.dp)) { Text("Try again") }
                }
                now == null -> Waiting("Opening the message")
                else -> Letter(model, now, pictures) { pictures = true }
            }
        }
    }
}

@Composable
private fun Letter(model: MailModel, opened: Opened, pictures: Boolean, onPictures: () -> Unit) {
    var link by remember { mutableStateOf<Link?>(null) }
    val height = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.height.toDp() }
    Column(Modifier.fillMaxSize()) {
        // The message scrolls by itself, so what is above it must leave room, however much there is to say.
        Column(Modifier.heightIn(max = height * 0.45f).verticalScroll(rememberScrollState())) {
            Top(opened)
            AiCard(model, opened)
            if (opened.canShowPictures && !pictures) {
                Notice(
                    "Pictures aren't shown. Loading them tells the sender that you opened this.",
                    "Show pictures",
                    onPress = onPictures,
                )
            }
            opened.attachments.forEach { AttachmentLine(model, opened, it) }
        }
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
        MessageWeb(
            opened.html,
            pictures && !opened.isSuspected,
            { link = opened.links.getOrNull(it) },
            Modifier.weight(1f).fillMaxWidth(),
        )
    }
    link?.let { LinkDialog(it) { link = null } }
}

@Composable
private fun Top(opened: Opened) {
    val row = opened.row
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(row.title, style = MaterialTheme.typography.titleLarge)
        Text(row.sender, style = MaterialTheme.typography.titleSmall)
        // Always shown, because a name can say anything.
        if (row.fromName.isNotBlank()) Text(row.fromEmail, style = MaterialTheme.typography.bodyMedium)
        val about = listOfNotNull(
            longDate(LocalContext.current, row.receivedAt) + ".",
            if (row.confirmed) "Your mail service confirmed this address." else "Nobody confirmed this address.",
            row.topic?.let { "Topic: $it." },
            if (row.checked) null else "Its text hasn't been checked for signs of a scam yet.",
        )
        Text(about.joinToString(" "), style = MaterialTheme.typography.bodySmall, color = quiet)
    }
    val group = row.group ?: return
    if (row.reasons.isEmpty() && group.advice == null) return
    val colors = when (group) {
        GroupName.POSSIBLE_SCAMS -> alarming()
        GroupName.LIKELY_SPAM, GroupName.NOT_SURE, GroupName.ACT_SOON, GroupName.FOUND_IN_SPAM -> careful()
        else -> CardDefaults.cardColors()
    }
    Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), colors = colors) {
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            Text(group.title, style = MaterialTheme.typography.titleSmall)
            row.reasons.forEach { Text("• $it", style = MaterialTheme.typography.bodyMedium) }
            group.advice?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
        }
    }
}

/** The Rust side decides this again. Here it only keeps "The AI is reading this" away. */
private val MailRow.mayBeReadByAi
    get() = when (group) {
        // Only mail in the inbox has a group.
        null, GroupName.POSSIBLE_SCAMS, GroupName.LIKELY_SPAM -> false
        else -> true
    }

/** What an AI model wrote about the message. It is asked now, if the person chose one and it hasn't read this. */
@Composable
private fun AiCard(model: MailModel, opened: Opened) {
    val row = opened.row
    var note by remember(row) {
        mutableStateOf(AiNote(row.summary, row.cautions).takeIf { row.summary != null || row.cautions.isNotEmpty() })
    }
    var state by remember(row) { mutableStateOf<String?>(null) }
    LaunchedEffect(row) {
        if (note != null || !row.mayBeReadByAi) return@LaunchedEffect
        try {
            if (model.mail.ask { ai() }.service == null) return@LaunchedEffect
            state = "The AI is reading this"
            note = model.mail.ask { readOpenedWithAi(row.account, row.id) }
            state = null
        } catch (why: Failure) {
            state = "The AI couldn't read this. ${why.reason}"
        }
    }
    state?.let { Hint(it) }
    note?.let { now ->
        val colors = if (now.cautions.isEmpty()) CardDefaults.cardColors() else careful()
        Card(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp), colors = colors) {
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("What the AI says", style = MaterialTheme.typography.titleSmall)
                now.cautions.forEach { Text(it, style = MaterialTheme.typography.bodyMedium) }
                now.summary?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
            }
        }
    }
}

@Composable
private fun AttachmentLine(model: MailModel, opened: Opened, attachment: Attachment) {
    val context = LocalContext.current
    val save = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/octet-stream"),
    ) { place ->
        if (place != null) model.saveAttachment(opened.row, attachment, place)
    }
    Row(Modifier.padding(start = 16.dp, end = 4.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
        Icon(painterResource(R.drawable.ic_attachment), "Attachment")
        Column(Modifier.weight(1f)) {
            Text(attachment.name, style = MaterialTheme.typography.bodyMedium)
            if (attachment.risky) {
                Text("It could run something, so the app doesn't open it.", style = MaterialTheme.typography.bodySmall)
            }
        }
        if (!attachment.risky && !opened.isSuspected) {
            TextButton({ model.openAttachment(context, opened.row, attachment) }) { Text("Open") }
            TextButton({ save.launch(plainFileName(attachment.name)) }) { Text("Save") }
        }
    }
}

@Composable
private fun RowScope.Buttons(model: MailModel, screen: Screen.Message, opened: Opened, onChanged: () -> Unit) {
    val row = opened.row
    var starred by remember(row) { mutableStateOf(row.starred) }
    var filing by remember { mutableStateOf(false) }
    IconButton({
        starred = !starred
        model.act(row, Action.Star(starred), if (starred) "Starred" else "Star removed")
    }) {
        Icon(
            painterResource(if (starred) R.drawable.ic_star else R.drawable.ic_star_outline),
            if (starred) "Remove star" else "Star",
        )
    }
    if (screen.place != FolderKind.ARCHIVE && screen.place != FolderKind.TRASH) {
        IconButton({ model.act(row, Action.Archive, "Archived", screen) }) {
            Icon(painterResource(R.drawable.ic_archive), "Archive")
        }
    }
    if (!opened.isSuspected) {
        IconButton({ filing = true }) { Icon(painterResource(R.drawable.ic_folder), "File") }
    }
    if (screen.place != FolderKind.TRASH) {
        IconButton({ model.act(row, Action.Trash, "Moved to Trash", screen) }) {
            Icon(painterResource(R.drawable.ic_trash), "Move to Trash")
        }
    }
    More(model, screen, opened, onChanged)
    if (filing) {
        FolderSheet(model, row.account, { filing = false }) { folder ->
            filing = false
            model.act(row, Action.File(folder.id), "Filed in ${folder.name}", screen)
        }
    }
}

/** What a button under More does. */
private class Extra(val label: String, val press: () -> Unit)

@Composable
private fun More(model: MailModel, screen: Screen.Message, opened: Opened, onChanged: () -> Unit) {
    var showing by remember { mutableStateOf(false) }
    IconButton({ showing = true }) { Icon(painterResource(R.drawable.ic_more), "More") }
    DropdownMenu(showing, { showing = false }) {
        extras(model, screen, opened, onChanged).forEach { extra ->
            DropdownMenuItem({ Text(extra.label) }, {
                showing = false
                extra.press()
            })
        }
    }
}

private fun extras(model: MailModel, screen: Screen.Message, opened: Opened, onChanged: () -> Unit): List<Extra> {
    val row: MailRow = opened.row
    fun judged(label: String, done: String, work: Engine.() -> Unit) = Extra(label) {
        model.press {
            model.mail.ask(work)
            onChanged()
            model.say(done)
        }
    }
    return listOfNotNull(
        Extra("Move to inbox") { model.act(row, Action.ToInbox, "Moved to your inbox", screen) }
            .takeIf { screen.place != FolderKind.INBOX || row.group == GroupName.FOUND_IN_SPAM },
        Extra("Mark as unread") { model.act(row, Action.Read(false), "Marked as unread", screen) }
            .takeIf { !opened.isSuspected },
        judged("Mark as known", "${row.fromEmail} now counts as known") { markKnown(row.account, row.id) }
            .takeIf { row.canMarkKnown },
        judged("Not a scam", "Moved out of Possible scams") { notScam(row.account, row.id) }
            .takeIf { row.canSayNotScam },
        judged("Undo Not a scam", "The app will judge it again") { takeBackNotScam(row.account, row.id) }
            .takeIf { row.cleared },
        judged("Not spam", "The app won't list this sender as spam") { notSpam(row.account, row.id) }
            .takeIf { row.canSayNotSpam },
        Extra("Later: hide until tomorrow") { model.note("Back tomorrow", screen) { later(row.account, row.id, true) } }
            .takeIf { screen.place == FolderKind.INBOX && !opened.isSuspected },
        Extra("Show headers") { model.go(Screen.Headers(row.account, row.id)) },
    )
}
