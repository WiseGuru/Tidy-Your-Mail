package app.mailtidy.android

import android.app.Application

class MailTidyApp : Application() {
    val mail by lazy { Mail(this) }
    val choices by lazy { Choices(this) }

    override fun onCreate() {
        super.onCreate()
        // What was opened last time. The person's own copies are elsewhere.
        attachmentFolder(this).deleteRecursively()
    }
}
