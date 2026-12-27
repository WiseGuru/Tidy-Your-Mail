package app.mailtidy.android

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.provider.ContactsContract.CommonDataKinds.Email
import androidx.core.content.ContextCompat

fun mayReadContacts(context: Context) =
    ContextCompat.checkSelfPermission(context, Manifest.permission.READ_CONTACTS) == PackageManager.PERMISSION_GRANTED

/** The email addresses in the phone's address book, and nothing else from it. */
fun contactAddresses(context: Context): List<String> {
    if (!mayReadContacts(context)) return emptyList()
    val found = context.contentResolver.query(Email.CONTENT_URI, arrayOf(Email.ADDRESS), null, null, null)
    return found?.use { cursor ->
        generateSequence { if (cursor.moveToNext()) cursor.getString(0).orEmpty() else null }
            .filter(String::isNotBlank).distinct().toList()
    }.orEmpty()
}
