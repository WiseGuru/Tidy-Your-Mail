package app.mailtidy.android

import android.content.Context
import androidx.core.content.edit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** What the person chose about the app itself. Nothing here is about mail. */
class Choices(context: Context) {
    private val saved = context.getSharedPreferences("choices", Context.MODE_PRIVATE)

    val byDate = Choice("by-date")
    val useContacts = Choice("use-contacts")

    /** They answered the question about contacts, so it isn't asked again. */
    val askedForContacts = Choice("asked-for-contacts")

    /** The same for AI reading. */
    val askedForAi = Choice("asked-for-ai")

    inner class Choice(private val name: String) {
        private val now = MutableStateFlow(saved.getBoolean(name, false))
        val on: StateFlow<Boolean> = now

        fun set(on: Boolean) {
            saved.edit { putBoolean(name, on) }
            now.value = on
        }
    }
}
