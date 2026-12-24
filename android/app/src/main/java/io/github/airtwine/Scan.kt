package io.github.airtwine

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.graphics.Paint
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.util.Log
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.geometry.Offset
import androidx.core.graphics.createBitmap
import androidx.core.graphics.scale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.airtwine_ffi.Paper
import uniffi.airtwine_ffi.Sheet
import uniffi.airtwine_ffi.Spot
import uniffi.airtwine_ffi.cleanPaper
import uniffi.airtwine_ffi.findPaper
import uniffi.airtwine_ffi.paperShape
import uniffi.airtwine_ffi.writePdf
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.nio.ByteBuffer
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/** A4 at 200 dots per inch, on its longer side. */
private const val LONG = 2339
/** More detail than this is lost on paper of that size anyway. */
private const val PHOTO = 3264
const val MAX_PAGES = 50

enum class Finish { CLEAN, INK, PLAIN }

/** Corners as parts of the width and the height, clockwise from the top left. */
class Photo(val picture: Bitmap, val corners: List<Offset>, val page: ScanPage? = null)

/** `photo` is what the camera saw, to choose other corners later. */
data class ScanPage(val file: File, val photo: File, val corners: List<Offset>, val finish: Finish, val turns: Int = 0)

/** A document on its way from the camera to a PDF. Outlives the screen, but not the process. */
class Scan(context: Context) {
    private val folder = File(context.cacheDir, "scan").apply {
        deleteRecursively()
        mkdirs()
    }
    /** Waits for its corners, because they were not clear or because the person wants others. */
    var photo by mutableStateOf<Photo?>(null)
    val pages = mutableStateListOf<ScanPage>()

    /** Becomes a page right away when the sheet is easy to see. */
    suspend fun take(picture: Bitmap) = withContext(Dispatchers.Default) {
        val paper = look(picture)
        val corners = paper?.corners?.map { Offset(it.x, it.y) } ?: EVERYTHING
        val shot = Photo(picture, corners)
        if (paper?.sure == true) accept(shot, corners) else photo = shot
    }

    suspend fun open(context: Context, uri: Uri) = withContext(Dispatchers.IO) {
        val picture = ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri)) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            val longest = max(info.size.width, info.size.height)
            if (longest > PHOTO) decoder.setTargetSize(max(1, info.size.width * PHOTO / longest), max(1, info.size.height * PHOTO / longest))
        }
        take(picture)
    }

    /** Keeps what is between the corners, seen from straight above. */
    suspend fun accept(shot: Photo, corners: List<Offset>) = withContext(Dispatchers.Default) {
        val file = save(flatten(shot.picture, corners), 94)
        val at = pages.indexOf(shot.page)
        if (at >= 0) {
            val old = pages[at]
            pages[at] = old.copy(file = file, corners = corners)
            old.file.delete()
        } else {
            pages.add(ScanPage(file, save(shot.picture, 88), corners, pages.lastOrNull()?.finish ?: Finish.CLEAN))
        }
        photo = null
    }

    /** Asks for the corners of a page again. */
    suspend fun reopen(page: ScanPage) = withContext(Dispatchers.IO) {
        val picture = BitmapFactory.decodeFile(page.photo.path) ?: throw IOException("the photo is gone")
        photo = Photo(picture, page.corners, page)
    }

    fun remove(page: ScanPage) {
        pages.remove(page)
        page.file.delete()
        page.photo.delete()
    }

    private fun save(picture: Bitmap, quality: Int): File {
        val file = File.createTempFile("page", ".jpg", folder)
        file.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, quality, it) }
        return file
    }

    /** One file with all pages, ready to go. */
    suspend fun pdf(name: String): Outgoing = withContext(Dispatchers.Default) {
        val sheets = pages.toList().map { page ->
            val picture = page.render(1)
            val jpeg = ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.JPEG, 80, it) }
            Sheet(jpeg.toByteArray(), picture.width.toUInt(), picture.height.toUInt())
        }
        val file = File.createTempFile("scan", ".pdf", folder)
        try {
            file.writeBytes(writePdf(sheets))
            val now = Date()
            val stamp = SimpleDateFormat("yyyy-MM-dd HH.mm", Locale.ROOT).format(now)
            Outgoing(ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY), "$name $stamp.pdf", file.length(), now.time)
        } finally {
            // An open file stays readable after it is deleted, and nothing is left behind.
            file.delete()
        }
    }

    fun close() {
        folder.deleteRecursively()
    }

    private companion object {
        val EVERYTHING = listOf(Offset(.08f, .08f), Offset(.92f, .08f), Offset(.92f, .92f), Offset(.08f, .92f))
    }
}

/** With a `sample` of 2 at half the size, which is quicker. */
fun ScanPage.render(sample: Int): Bitmap {
    val options = BitmapFactory.Options().apply {
        inSampleSize = sample
        inMutable = true
    }
    val picture = BitmapFactory.decodeFile(file.path, options) ?: throw IOException("the page is gone")
    if (finish != Finish.PLAIN) {
        val pixels = ByteArray(picture.byteCount)
        picture.copyPixelsToBuffer(ByteBuffer.wrap(pixels))
        val clean = cleanPaper(pixels, picture.width.toUInt(), picture.height.toUInt(), finish == Finish.INK)
        picture.copyPixelsFromBuffer(ByteBuffer.wrap(clean))
    }
    return picture.turned(turns * 90)
}

fun Bitmap.turned(degrees: Int): Bitmap =
    if (degrees % 360 == 0) this else Bitmap.createBitmap(this, 0, 0, width, height, Matrix().apply { postRotate(degrees.toFloat()) }, true)

private fun look(picture: Bitmap): Paper? {
    val part = min(1f, 1280f / max(picture.width, picture.height))
    val small = picture.scale((picture.width * part).roundToInt(), (picture.height * part).roundToInt())
    val colors = IntArray(small.width * small.height)
    small.getPixels(colors, 0, small.width, 0, 0, small.width, small.height)
    val grey = ByteArray(colors.size) {
        val color = colors[it]
        (((color shr 16 and 255) * 77 + (color shr 8 and 255) * 150 + (color and 255) * 29) shr 8).toByte()
    }
    return findPaper(grey, small.width.toUInt(), small.height.toUInt(), small.width.toUInt())
}

private fun flatten(picture: Bitmap, corners: List<Offset>): Bitmap {
    val at = corners.map { Offset(it.x * picture.width, it.y * picture.height) }
    fun side(a: Int, b: Int) = (at[a] - at[b]).getDistance()
    var width = max(side(0, 1), side(3, 2)).coerceAtLeast(16f)
    var height = max(side(0, 3), side(1, 2)).coerceAtLeast(16f)
    // A sheet seen at an angle looks shorter than it is.
    val shape = paperShape(corners.map { Spot(it.x, it.y) }, picture.width.toUInt(), picture.height.toUInt())
    if (width / height < shape) width = height * shape else height = width / shape
    val part = min(1f, LONG / max(width, height))
    val flat = createBitmap((width * part).roundToInt().coerceAtLeast(1), (height * part).roundToInt().coerceAtLeast(1))
    val (right, bottom) = flat.width.toFloat() to flat.height.toFloat()
    val matrix = Matrix()
    val fits = matrix.setPolyToPoly(
        at.flatMap { listOf(it.x, it.y) }.toFloatArray(), 0, floatArrayOf(0f, 0f, right, 0f, right, bottom, 0f, bottom), 0, 4,
    )
    if (!fits) Log.w(TAG, "these corners make no sheet")
    Canvas(flat).drawBitmap(picture, matrix, Paint(Paint.FILTER_BITMAP_FLAG or Paint.ANTI_ALIAS_FLAG))
    return flat
}
