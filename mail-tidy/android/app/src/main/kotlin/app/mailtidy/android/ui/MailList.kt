package app.mailtidy.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.mailtidy.android.R
import app.mailtidy.android.engine.Row as MailRow

/** Lines of text wider than this are hard to read. */
val READABLE = 840.dp

@Composable
fun Centered(padding: PaddingValues, content: @Composable () -> Unit) {
    Box(Modifier.fillMaxSize().padding(padding), contentAlignment = Alignment.TopCenter) {
        Box(Modifier.widthIn(max = READABLE).fillMaxSize()) { content() }
    }
}

@Composable
fun Waiting(text: String) {
    Column(
        Modifier.fillMaxSize().padding(32.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        CircularProgressIndicator()
        Text(text, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
fun Hint(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        modifier.padding(horizontal = 16.dp, vertical = 12.dp),
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
fun Heading(text: String, modifier: Modifier = Modifier) {
    Text(
        text,
        modifier.padding(start = 16.dp, end = 16.dp, top = 24.dp, bottom = 8.dp).semantics { heading() },
        style = MaterialTheme.typography.titleMedium,
        color = MaterialTheme.colorScheme.primary,
    )
}

/** `where` sets the same message apart if it is in two lists. */
fun LazyListScope.mail(rows: List<MailRow>, where: String, accountOf: (MailRow) -> String?, onOpen: (MailRow) -> Unit) {
    items(rows, key = { "$where ${it.account} ${it.id}" }) { row ->
        MailLine(row, accountOf(row)) { onOpen(row) }
        HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
    }
}

@Composable
private fun MailLine(row: MailRow, account: String?, onOpen: () -> Unit) {
    val weight = if (row.unread) FontWeight.Bold else FontWeight.Normal
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onOpen)
            .semantics { stateDescription = if (row.unread) "Unread" else "Read" }
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            OneLine(row.sender, Modifier.weight(1f), MaterialTheme.typography.titleMedium.copy(fontWeight = weight))
            if (row.starred) {
                Icon(
                    painterResource(R.drawable.ic_star),
                    "Starred",
                    Modifier.size(16.dp),
                    MaterialTheme.colorScheme.tertiary,
                )
            }
            Text(
                shortDate(LocalContext.current, row.receivedAt),
                style = MaterialTheme.typography.labelMedium,
                color = quiet,
            )
        }
        OneLine(row.title, style = MaterialTheme.typography.bodyLarge.copy(fontWeight = weight))
        val about = row.summary?.let { "AI: $it" } ?: row.preview
        if (about.isNotBlank()) {
            OneLine(about, style = MaterialTheme.typography.bodyMedium.copy(color = quiet))
        }
        val from = listOfNotNull(row.topic, account).joinToString(" · ")
        if (from.isNotEmpty()) OneLine(from, style = MaterialTheme.typography.labelMedium.copy(color = quiet))
    }
}

@Composable
fun OneLine(text: String, modifier: Modifier = Modifier, style: TextStyle) {
    Text(text, modifier, style = style, maxLines = 1, overflow = TextOverflow.Ellipsis)
}
