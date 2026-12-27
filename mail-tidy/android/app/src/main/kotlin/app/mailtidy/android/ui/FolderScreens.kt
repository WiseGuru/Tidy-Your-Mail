package app.mailtidy.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.mailtidy.android.MailModel
import app.mailtidy.android.R
import app.mailtidy.android.Screen
import app.mailtidy.android.engine.FolderKind
import app.mailtidy.android.engine.FolderView

@Composable
fun FoldersScreen(model: MailModel) {
    val all by remember { model.watch { accounts().map { it to folders(it.id) } } }.collectAsStateWithLifecycle(null)
    Frame("Folders", model) { padding ->
        Centered(padding) {
            val now = all
            if (now == null) Waiting("Opening your folders")
            if (now?.isEmpty() == true) Hint("No account is connected.")
            LazyColumn(Modifier.fillMaxSize()) {
                now?.forEach { (account, folders) ->
                    item(key = account.id) { Heading(account.address) }
                    items(folders, key = { "${account.id} ${it.id}" }) { folder ->
                        FolderLine(folder) { model.go(Screen.Folder(account.id, folder.id, folder.name, folder.kind)) }
                    }
                }
            }
        }
    }
}

private val FolderView.icon: Int
    get() = when (kind) {
        FolderKind.INBOX -> R.drawable.ic_inbox
        FolderKind.ARCHIVE -> R.drawable.ic_archive
        FolderKind.TRASH -> R.drawable.ic_trash
        FolderKind.SPAM -> R.drawable.ic_warning
        FolderKind.SENT, FolderKind.DRAFTS, FolderKind.OWN -> R.drawable.ic_folder
    }

@Composable
fun FolderLine(folder: FolderView, onOpen: () -> Unit) {
    ListItem(
        headlineContent = { Text(folder.name) },
        // Folders inside folders are set in, but never off the screen.
        modifier = Modifier.clickable(onClick = onOpen).padding(start = (folder.depth.toInt().coerceAtMost(5) * 16).dp),
        leadingContent = { Icon(painterResource(folder.icon), contentDescription = null) },
        trailingContent = { if (folder.unread > 0u) Text("${folder.unread} unread") },
        // It is also shown on a sheet, which has another color.
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    )
}

@Composable
fun FolderScreen(model: MailModel, folder: Screen.Folder) {
    var most by remember { mutableStateOf(PAGE) }
    val rows by remember(most) {
        model.watch { folder(folder.account, folder.id, most) }
    }.collectAsStateWithLifecycle(null)
    var asking by remember { mutableStateOf(false) }
    var ended by remember { mutableStateOf(false) }
    Frame(folder.name, model) { padding ->
        Centered(padding) {
            val now = rows ?: return@Centered Waiting("Opening the folder")
            LazyColumn(Modifier.fillMaxSize()) {
                if (now.isEmpty()) item(key = "empty") { Hint("No mail from this folder is on the phone.") }
                mail(now, "folder", { null }) { model.go(Screen.Message(it.account, it.id, folder.kind)) }
                item(key = "older") {
                    when {
                        now.size.toUInt() >= most -> TextButton({ most += PAGE }) { Text("Show more") }
                        ended -> Hint("That's all the mail in this folder.")
                        asking -> Hint("Looking for older mail")
                        else -> TextButton({
                            asking = true
                            model.press {
                                try {
                                    ended = !model.mail.ask { older(folder.account, folder.id) }
                                    most += PAGE
                                } finally {
                                    asking = false
                                }
                            }
                        }) { Text("Look for older mail") }
                    }
                }
            }
        }
    }
}

private const val PAGE = 200u
