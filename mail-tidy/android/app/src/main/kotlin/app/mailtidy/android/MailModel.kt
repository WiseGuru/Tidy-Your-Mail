package app.mailtidy.android

import android.content.Context
import android.net.Uri
import androidx.compose.runtime.mutableStateListOf
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider.AndroidViewModelFactory.Companion.APPLICATION_KEY
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import app.mailtidy.android.engine.AccountView
import app.mailtidy.android.engine.Action
import app.mailtidy.android.engine.Alerts
import app.mailtidy.android.engine.Attachment
import app.mailtidy.android.engine.Engine
import app.mailtidy.android.engine.Failure
import app.mailtidy.android.engine.FolderKind
import app.mailtidy.android.engine.GroupName
import app.mailtidy.android.engine.Row
import app.mailtidy.android.engine.Service
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.transform
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

sealed interface Screen {
    /** The ones in the bar at the bottom. */
    enum class Main : Screen { INBOX, FOLDERS, SEARCH, ALERTS, SETTINGS }

    /** `topic` is one part of the group, or null for what is in no topic. */
    data class Group(val name: GroupName, val topic: String? = null) : Screen
    data object Later : Screen

    /** `place` is the kind of folder it was opened from, or null if nobody knows, as in a search. */
    data class Message(val account: String, val id: String, val place: FolderKind?) : Screen
    data class Headers(val account: String, val id: String) : Screen
    data class Folder(val account: String, val id: String, val name: String, val kind: FolderKind) : Screen

    /** `service` and `address` are filled in when the person has to sign in again. */
    data class Connect(val service: Service?, val address: String) : Screen
    data object MarkedSenders : Screen
    data object Ai : Screen
}

/** A line at the bottom of the screen. `undo` is the number of the change that it can take back. */
data class Said(val text: String, val undo: Long? = null)

class MailModel(private val app: MailTidyApp) : ViewModel() {
    val mail = app.mail
    val choices = app.choices

    val screens = mutableStateListOf<Screen>(Screen.Main.INBOX)

    private val saying = Channel<Said>(Channel.BUFFERED)
    val said: Flow<Said> = saying.receiveAsFlow()

    private val breaking = MutableStateFlow<String?>(null)

    /** Why nothing can be shown at all, such as full storage. */
    val broken: StateFlow<String?> = breaking

    val accounts: StateFlow<List<AccountView>?> = kept { accounts() }
    val alerts: StateFlow<Alerts?> = kept { alerts() }

    init {
        viewModelScope.launch { mail.problem.collect { say(it) } }
        if (choices.useContacts.on.value) mail.shareContacts(on = true)
    }

    /** Asks again whenever something changed. A StateFlow leaves out changes that come while it asks. */
    fun <T> watch(work: Engine.() -> T): Flow<T> = mail.version.transform {
        try {
            emit(mail.ask(work))
            breaking.value = null
        } catch (why: Failure) {
            breaking.value = why.reason
        }
    }

    private fun <T> kept(work: Engine.() -> T): StateFlow<T?> =
        watch(work).stateIn(viewModelScope, SharingStarted.WhileSubscribed(STAY_MILLIS), null)

    fun go(to: Screen) {
        if (to is Screen.Main) screens.clear()
        screens.add(to)
    }

    fun back() {
        if (screens.size > 1) screens.removeAt(screens.lastIndex) else go(Screen.Main.INBOX)
    }

    /** Leaves this screen, unless the person has already. */
    private fun leave(screen: Screen) {
        if (screens.lastOrNull() == screen) back()
    }

    fun say(text: String, undo: Long? = null) {
        saying.trySend(Said(text, undo))
    }

    /** Does what a button asks for, and says why if it can't. */
    fun press(work: suspend () -> Unit) {
        viewModelScope.launch {
            try {
                work()
            } catch (why: Failure) {
                say(why.reason)
            }
        }
    }

    fun act(row: Row, action: Action, done: String, leaves: Screen? = null) = press {
        val number = mail.ask { act(row.account, row.id, action) }
        leaves?.let(::leave)
        say(done, undo = number)
        mail.work()
    }

    fun undo(number: Long) = press {
        mail.ask { undo(number) }
        mail.work()
    }

    /** For what only this app remembers, so that no mail service has to be asked. */
    fun note(done: String, leaves: Screen? = null, work: Engine.() -> Unit) = press {
        mail.ask(work)
        leaves?.let(::leave)
        say(done)
    }

    fun setContacts(on: Boolean) {
        choices.askedForContacts.set(true)
        choices.useContacts.set(on)
        mail.shareContacts(on)
    }

    private suspend fun download(row: Row, attachment: Attachment): File {
        val file = newAttachmentFile(app)
        mail.ask { saveAttachment(row.account, row.id, attachment.part, file.path) }
        return file
    }

    /** `context` is the activity, from which another app opens. */
    fun openAttachment(context: Context, row: Row, attachment: Attachment) = press {
        if (typeOf(attachment.name) == null) {
            say("The phone doesn't know this kind of file. You can save it instead.")
            return@press
        }
        say("Downloading ${attachment.name}")
        if (!openFile(context, download(row, attachment), attachment.name)) {
            say("No app on this phone can open this. You can save it instead.")
        }
    }

    fun saveAttachment(row: Row, attachment: Attachment, place: Uri) = press {
        val file = download(row, attachment)
        val saved = withContext(Dispatchers.IO) { copyTo(app, file, place) }
        say(if (saved) "Saved ${attachment.name}" else "The attachment couldn't be saved there.")
    }

    companion object {
        /** Long enough to turn the phone without asking again. */
        private const val STAY_MILLIS = 5_000L

        val factory = viewModelFactory { initializer { MailModel(this[APPLICATION_KEY] as MailTidyApp) } }
    }
}
