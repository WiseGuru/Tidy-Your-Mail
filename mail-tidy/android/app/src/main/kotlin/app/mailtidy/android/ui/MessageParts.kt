package app.mailtidy.android.ui

import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.mailtidy.android.MailModel
import app.mailtidy.android.Screen
import app.mailtidy.android.engine.Failure
import app.mailtidy.android.engine.FolderKind
import app.mailtidy.android.engine.FolderView
import app.mailtidy.android.engine.HeaderView
import app.mailtidy.android.engine.Link
import app.mailtidy.android.reason
import app.mailtidy.android.start

/** What another app is asked to open, or null for anything but a web page or an email address. */
private fun intentFor(link: Link): Intent? {
    val address = link.address.toUri()
    return when (address.scheme?.lowercase()) {
        "http", "https" -> Intent(Intent.ACTION_VIEW, address).addCategory(Intent.CATEGORY_BROWSABLE)
        // Only the address. A link can also hold a text, copies to others and files to attach.
        "mailto" -> Intent(Intent.ACTION_SENDTO, Uri.fromParts("mailto", link.site, null))
        else -> null
    }
}

/** Shows where a link really goes, before anything opens. */
@Composable
fun LinkDialog(link: Link, onClose: () -> Unit) {
    val context = LocalContext.current
    val isMail = link.address.startsWith("mailto:")
    var failed by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(if (isMail) "Write to this address?" else "Open this site?") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(link.site, style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
                link.says?.let {
                    Text(
                        "The message says $it, but the link goes to ${link.site}. That is a common trick.",
                        color = MaterialTheme.colorScheme.error,
                    )
                }
                if (link.host != link.site) Text("Full name: ${link.host}", style = MaterialTheme.typography.bodyMedium)
                if (!isMail) {
                    Text(
                        "If it asks for a password or money, type the site's address yourself instead.",
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
                if (failed) Text("No app on this phone can open this.", color = MaterialTheme.colorScheme.error)
            }
        },
        confirmButton = {
            TextButton({
                val opened = intentFor(link)?.let { start(context, it) } == true
                if (opened) onClose() else failed = true
            }) { Text("Open") }
        },
        dismissButton = { TextButton(onClose) { Text("Cancel") } },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FolderSheet(model: MailModel, account: String, onClose: () -> Unit, onChoose: (FolderView) -> Unit) {
    val folders by remember {
        model.watch { folders(account).filter { it.kind == FolderKind.OWN } }
    }.collectAsStateWithLifecycle(null)
    ModalBottomSheet(onDismissRequest = onClose) {
        Heading("File in")
        LazyColumn {
            if (folders?.isEmpty() == true) item {
                Hint("You have no folders of your own yet. Make one at your mail service.")
            }
            items(folders.orEmpty(), key = { it.id }) { folder -> FolderLine(folder) { onChoose(folder) } }
        }
    }
}

@Composable
fun HeadersScreen(model: MailModel, screen: Screen.Headers) {
    var headers by remember { mutableStateOf<List<HeaderView>?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        try {
            headers = model.mail.ask { headers(screen.account, screen.id) }
        } catch (why: Failure) {
            problem = why.reason
        }
    }
    Frame("Headers", model) { padding ->
        Centered(padding) {
            val now = headers
            when {
                problem != null -> Hint(problem.orEmpty())
                now == null -> Waiting("Asking your mail service")
                else -> SelectionContainer {
                    LazyColumn(Modifier.fillMaxSize()) {
                        items(now) { header ->
                            Column(Modifier.padding(horizontal = 16.dp, vertical = 6.dp)) {
                                Text(header.name, style = MaterialTheme.typography.labelLarge)
                                Text(header.value, style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
        }
    }
}
