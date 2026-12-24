package io.github.airtwine

import android.Manifest.permission.READ_EXTERNAL_STORAGE
import android.Manifest.permission.READ_MEDIA_IMAGES
import android.Manifest.permission.READ_MEDIA_VIDEO
import android.Manifest.permission.READ_MEDIA_VISUAL_USER_SELECTED
import android.content.ContentUris
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.provider.MediaStore.Files.FileColumns
import android.util.Log
import android.util.Size
import uniffi.airtwine_ffi.Album
import uniffi.airtwine_ffi.Original
import uniffi.airtwine_ffi.Photo
import uniffi.airtwine_ffi.Photos
import java.io.ByteArrayOutputStream
import java.lang.ref.SoftReference
import kotlin.math.max

private const val QUALITY = 82

/** The pictures and videos of the phone, for the computer. Nothing is copied before it is asked for. */
class Gallery(private val context: Context) : Album {
    private val files = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL)

    /** As of the last time that the computer started at the top, so that nothing moves while it scrolls. */
    @Volatile
    private var known = SoftReference<List<Photo>>(null)

    override fun photos(skip: UInt, count: UInt): Photos? {
        if (!allowed(context)) return null
        val all = known.get().takeIf { skip > 0u } ?: look().also { known = SoftReference(it) }
        return Photos(all.drop(skip.toInt()).take(count.toInt()), all.size.toUInt())
    }

    private fun look(): List<Photo> {
        val columns = arrayOf(
            FileColumns._ID, FileColumns.DISPLAY_NAME, FileColumns.SIZE, FileColumns.DATE_TAKEN,
            FileColumns.DATE_MODIFIED, FileColumns.MEDIA_TYPE, FileColumns.DURATION,
        )
        val wanted = "${FileColumns.MEDIA_TYPE} IN (${FileColumns.MEDIA_TYPE_IMAGE}, ${FileColumns.MEDIA_TYPE_VIDEO})"
        val found = ArrayList<Photo>()
        try {
            context.contentResolver.query(files, columns, wanted, null, null)?.use { row ->
                while (row.moveToNext()) {
                    val video = row.getInt(5) == FileColumns.MEDIA_TYPE_VIDEO
                    // Not every picture knows when it was taken.
                    val time = row.getLong(3).takeIf { it > 0 } ?: (row.getLong(4) * 1000)
                    found += Photo(
                        id = row.getLong(0).toULong(), name = row.getString(1).orEmpty(), size = row.getLong(2).coerceAtLeast(0).toULong(),
                        time = time.coerceAtLeast(0).toULong(), video = video,
                        length = if (video) (row.getLong(6) / 1000).coerceAtLeast(0).toUInt() else 0u,
                    )
                }
            }
        } catch (err: RuntimeException) {
            // The media database of some phones is broken in ways of its own.
            Log.w(TAG, "the pictures cannot be listed", err)
        }
        found.sortWith(compareByDescending<Photo> { it.time }.thenByDescending { it.id })
        return found
    }

    override fun preview(id: ULong, side: UInt): ByteArray? = read(id) { uri ->
        val wanted = side.toInt()
        var picture = context.contentResolver.loadThumbnail(uri, Size(wanted, wanted), null)
        val longer = max(picture.width, picture.height)
        if (longer > wanted * 5 / 4) {
            val part = wanted.toFloat() / longer
            val (width, height) = listOf(picture.width, picture.height).map { (it * part).toInt().coerceAtLeast(1) }
            picture = Bitmap.createScaledBitmap(picture, width, height, true)
        }
        ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.JPEG, QUALITY, it) }.toByteArray()
    }

    override fun open(id: ULong): Original? = read(id) { uri ->
        val name = context.contentResolver.query(uri, arrayOf(FileColumns.DISPLAY_NAME, FileColumns.DATE_MODIFIED), null, null, null)
            ?.use { row -> if (row.moveToFirst()) row.getString(0).orEmpty() to row.getLong(1) * 1000 else null }
        val file = name?.let { context.contentResolver.openFileDescriptor(uri, "r") }
        if (name == null || file == null) return@read null
        val size = file.statSize
        if (size < 0) {
            file.close()
            return@read null
        }
        Original(file.detachFd(), name.first.ifEmpty { "$id" }, size.toULong(), name.second.coerceAtLeast(0).toULong())
    }

    private fun <T> read(id: ULong, how: (Uri) -> T?): T? = if (!allowed(context)) null else try {
        how(ContentUris.withAppendedId(files, id.toLong()))
    } catch (err: Exception) {
        // Deleted meanwhile, or a file that is no picture inside.
        Log.i(TAG, "picture $id: $err")
        null
    }

    companion object {
        /** What to ask the person for. */
        val PERMISSIONS = when {
            Build.VERSION.SDK_INT >= 34 -> arrayOf(READ_MEDIA_IMAGES, READ_MEDIA_VIDEO, READ_MEDIA_VISUAL_USER_SELECTED)
            Build.VERSION.SDK_INT >= 33 -> arrayOf(READ_MEDIA_IMAGES, READ_MEDIA_VIDEO)
            else -> arrayOf(READ_EXTERNAL_STORAGE)
        }

        /** Since Android 14 the person may allow only some pictures. The computer then sees those. */
        fun allowed(context: Context) = PERMISSIONS.any { context.checkSelfPermission(it) == PERMISSION_GRANTED }
    }
}
