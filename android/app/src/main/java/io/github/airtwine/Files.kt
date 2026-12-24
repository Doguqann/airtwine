package io.github.airtwine

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.util.Log
import androidx.core.content.FileProvider
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

/** Files from the computer. Everyone finds this folder, and no permission is needed since Android 11. */
val downloads: File
    get() = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS), "Airtwine")

/** Open and ready to go. */
class Outgoing(val file: ParcelFileDescriptor, val name: String, val size: Long, val modified: Long)

/**
 * The permission to read `uri` can end with the screen that got it, so call this first.
 *
 * Throws an [IOException] when the file cannot be read.
 */
fun openOutgoing(context: Context, uri: Uri): Outgoing {
    // Anything else could make this app send its own private files.
    if (uri.scheme != ContentResolver.SCHEME_CONTENT) throw IOException("not a shared file")
    val resolver = context.contentResolver
    val file = try {
        resolver.openFileDescriptor(uri, "r")
    } catch (err: SecurityException) {
        throw IOException(err)
    } ?: throw IOException("the other app gave nothing")
    var name: String? = null
    var modified = 0L
    try {
        resolver.query(uri, null, null, null, null)?.use { row ->
            if (!row.moveToFirst()) return@use
            val nameAt = row.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            if (nameAt >= 0) name = row.getString(nameAt)
            val modifiedAt = row.getColumnIndex(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
            if (modifiedAt >= 0) modified = row.getLong(modifiedAt)
        }
    } catch (_: RuntimeException) {
        // Some apps answer this badly. The file itself is what counts.
    }
    if (modified == 0L) {
        modified = runCatching { Os.fstat(file.fileDescriptor).st_mtime * 1000 }.getOrDefault(0)
    }
    return Outgoing(file, name ?: uri.lastPathSegment ?: "file", file.statSize, modified)
}

/** Leaves out what cannot be read. */
suspend fun Context.openAll(uris: List<Uri>): List<Outgoing> = withContext(Dispatchers.IO) {
    uris.mapNotNull {
        try {
            openOutgoing(this@openAll, it)
        } catch (err: IOException) {
            Log.w(TAG, "cannot open a file", err)
            null
        }
    }
}

/** An address for a file in the common box that other apps may read. */
fun shelfUri(context: Context, path: String): Uri = FileProvider.getUriForFile(context, "${context.packageName}.clipboard", File(path))

/** Cloud apps stream their files. Those are copied first, because sending may need to jump back. */
fun Outgoing.seekable(context: Context): Outgoing {
    try {
        Os.lseek(file.fileDescriptor, 0, OsConstants.SEEK_SET)
        if (size >= 0) return this
    } catch (_: ErrnoException) {
    }
    val copy = File.createTempFile("send", null, context.cacheDir)
    try {
        ParcelFileDescriptor.AutoCloseInputStream(file).use { from ->
            copy.outputStream().use { from.copyTo(it, 1 shl 16) }
        }
        val opened = ParcelFileDescriptor.open(copy, ParcelFileDescriptor.MODE_READ_ONLY)
        return Outgoing(opened, name, copy.length(), modified)
    } finally {
        // An open file stays readable after it is deleted, and nothing is left behind.
        copy.delete()
    }
}
