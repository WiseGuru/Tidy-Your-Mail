package app.mailtidy.android.ui

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.PaddingValues
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.mailtidy.android.MailModel
import app.mailtidy.android.R
import app.mailtidy.android.Screen

private val LocalSnackbars = staticCompositionLocalOf { SnackbarHostState() }

private enum class Tab(val screen: Screen.Main, val label: String, @DrawableRes val icon: Int) {
    INBOX(Screen.Main.INBOX, "Inbox", R.drawable.ic_inbox),
    FOLDERS(Screen.Main.FOLDERS, "Folders", R.drawable.ic_folder),
    SEARCH(Screen.Main.SEARCH, "Search", R.drawable.ic_search),
    ALERTS(Screen.Main.ALERTS, "Alerts", R.drawable.ic_alerts),
    SETTINGS(Screen.Main.SETTINGS, "Settings", R.drawable.ic_settings),
}

@Composable
fun App(model: MailModel) {
    val snackbars = LocalSnackbars.current
    LaunchedEffect(model) {
        model.said.collect { said ->
            // What comes next matters more than what was said before.
            snackbars.currentSnackbarData?.dismiss()
            val label = if (said.undo == null) null else "Undo"
            val pressed = snackbars.showSnackbar(said.text, label, duration = SnackbarDuration.Long)
            if (pressed == SnackbarResult.ActionPerformed) said.undo?.let(model::undo)
        }
    }
    val screen = model.screens.last()
    BackHandler(enabled = screen != Screen.Main.INBOX, onBack = model::back)
    // What a screen remembers belongs to that one message or folder.
    key(screen) { ScreenOf(screen, model) }
}

@Composable
private fun ScreenOf(screen: Screen, model: MailModel) = when (screen) {
    Screen.Main.INBOX -> InboxScreen(model)
    Screen.Main.FOLDERS -> FoldersScreen(model)
    Screen.Main.SEARCH -> SearchScreen(model)
    Screen.Main.ALERTS -> AlertsScreen(model)
    Screen.Main.SETTINGS -> SettingsScreen(model)
    Screen.Later -> LaterScreen(model)
    Screen.Ai -> AiScreen(model)
    Screen.MarkedSenders -> MarkedSendersScreen(model)
    is Screen.Group -> GroupScreen(model, screen.name, screen.topic)
    is Screen.Message -> MessageScreen(model, screen)
    is Screen.Headers -> HeadersScreen(model, screen)
    is Screen.Folder -> FolderScreen(model, screen)
    is Screen.Connect -> ConnectScreen(model, screen)
}

/** The frame of every screen. The main ones have the bar for changing between them. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun Frame(
    title: String,
    model: MailModel,
    actions: @Composable RowScope.() -> Unit = {},
    content: @Composable (PaddingValues) -> Unit,
) {
    val current = model.screens.last() as? Screen.Main
    val width = with(LocalDensity.current) { LocalWindowInfo.current.containerSize.width.toDp() }
    // Where Material changes from a bar below to a rail at the side.
    val wide = width >= 600.dp
    val alerts by model.alerts.collectAsStateWithLifecycle()
    val undone = alerts?.notDone?.size ?: 0
    Row {
        if (current != null && wide) MainRail(current, undone, model::go)
        Scaffold(
            Modifier.weight(1f),
            topBar = {
                TopAppBar(
                    title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    navigationIcon = { if (current == null) BackButton(model::back) },
                    actions = actions,
                )
            },
            bottomBar = { if (current != null && !wide) MainBar(current, undone, model::go) },
            snackbarHost = { SnackbarHost(LocalSnackbars.current) },
            content = content,
        )
    }
}

@Composable
private fun BackButton(onBack: () -> Unit) {
    IconButton(onBack) { Icon(painterResource(R.drawable.ic_back), "Back") }
}

@Composable
private fun MainBar(current: Screen.Main, undone: Int, go: (Screen) -> Unit) = NavigationBar {
    Tab.entries.forEach { tab ->
        NavigationBarItem(
            current == tab.screen,
            { go(tab.screen) },
            { TabIcon(tab, undone) },
            label = { Text(tab.label) },
        )
    }
}

@Composable
private fun MainRail(current: Screen.Main, undone: Int, go: (Screen) -> Unit) = NavigationRail {
    Tab.entries.forEach { tab ->
        NavigationRailItem(
            current == tab.screen,
            { go(tab.screen) },
            { TabIcon(tab, undone) },
            label = { Text(tab.label) },
        )
    }
}

@Composable
private fun TabIcon(tab: Tab, undone: Int) = BadgedBox(
    badge = { if (tab == Tab.ALERTS && undone > 0) Badge { Text(undone.toString()) } },
) {
    // The label beside it says the same.
    Icon(painterResource(tab.icon), contentDescription = null)
}
