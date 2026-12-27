package app.mailtidy.android

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import java.io.File
import java.io.IOException
import java.util.UUID

fun attachmentFolder(context: Context) = File(context.cacheDir, "attachments")

/** An empty place for a download. The sender's name for it is never part of the path. */
fun newAttachmentFile(context: Context): File {
    val folder = attachmentFolder(context)
    folder.mkdirs()
    return File(folder, UUID.randomUUID().toString())
}

/** The sender's name for a file, as a suggestion. Without anything that means a folder. */
fun plainFileName(name: String): String {
    val plain = name.map { if (it.isISOControl() || it in "/\\:*?\"<>|") '_' else it }.joinToString("")
    return plain.trim('.', ' ').takeLast(MAX_NAME).ifEmpty { "attachment" }
}

/**
 * The type that the file's name stands for, or null. The type that the sender gave isn't used: a
 * program that says it is a picture would otherwise reach whatever opens programs.
 */
fun typeOf(name: String): String? =
    MimeTypeMap.getSingleton().getMimeTypeFromExtension(name.substringAfterLast('.', "").lowercase())

/** Shows a downloaded file in another app, which may read this one file. False if no app can. */
fun openFile(context: Context, file: File, name: String): Boolean {
    val type = typeOf(name) ?: return false
    val address = FileProvider.getUriForFile(context, context.packageName + ".files", file, plainFileName(name))
    val open = Intent(Intent.ACTION_VIEW).setDataAndType(address, type).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    return start(context, open)
}

fun start(context: Context, intent: Intent): Boolean = try {
    context.startActivity(intent)
    true
} catch (_: ActivityNotFoundException) {
    false
}

/** Copies a download to the place the person picked. */
fun copyTo(context: Context, file: File, place: Uri): Boolean = try {
    val out = context.contentResolver.openOutputStream(place) ?: throw IOException("No stream")
    out.use { to -> file.inputStream().use { it.copyTo(to) } }
    true
} catch (_: IOException) {
    false
} finally {
    file.delete()
}

private const val MAX_NAME = 120
