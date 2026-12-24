package io.github.airtwine.ui

import android.content.Context
import android.net.Uri
import android.text.format.DateFormat
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.annotation.DrawableRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import io.github.airtwine.Item
import io.github.airtwine.Kind
import io.github.airtwine.Progress
import io.github.airtwine.R
import uniffi.airtwine_ffi.Computer
import uniffi.airtwine_ffi.Route
import java.text.NumberFormat
import java.util.Date

@Composable
fun status(computer: Computer): String {
    if (!computer.online) return stringResource(R.string.offline_state)
    val where = when (computer.route) {
        Route.LOCAL -> R.string.route_local
        Route.DIRECT -> R.string.route_direct
        Route.RELAY -> R.string.route_relay
        null -> R.string.online_state
    }
    val battery = computer.battery ?: return stringResource(where)
    val percent = NumberFormat.getPercentInstance().format(battery.toInt() / 100.0)
    val words = stringResource(if (computer.charging) R.string.battery_charging else R.string.battery, percent)
    return "${stringResource(where)}, $words"
}

fun Item.title(): String = when (kind) {
    Kind.FILE -> text
    Kind.LINK -> Uri.parse(text).host?.removePrefix("www.") ?: text
    Kind.TEXT -> text.trim().lineSequence().firstOrNull().orEmpty().take(200)
}

@Composable
fun Item.detail(online: Boolean): String {
    val context = LocalContext.current
    val total = Formatter.formatShortFileSize(context, size)
    return when (progress) {
        Progress.DONE -> {
            val what = when (kind) {
                Kind.FILE -> total
                Kind.LINK -> Uri.parse(text).let { it.path.orEmpty().trimEnd('/') }.ifEmpty { stringResource(R.string.kind_link) }
                Kind.TEXT -> stringResource(R.string.kind_text)
            }
            "$what, ${time(context)}"
        }
        Progress.RUNNING -> stringResource(R.string.so_far, Formatter.formatShortFileSize(context, done), total)
        Progress.WAITING -> when {
            online -> stringResource(R.string.waiting, total)
            done > 0 -> stringResource(R.string.paused, Formatter.formatShortFileSize(context, done), total)
            else -> stringResource(R.string.waiting_away, total)
        }
        Progress.NEEDS_CONSENT -> stringResource(R.string.needs_consent, total)
        Progress.CANCELLED -> stringResource(R.string.cancelled)
        Progress.NOT_SAVED -> stringResource(if (incoming) R.string.not_saved_here else R.string.not_saved_there)
        Progress.CORRUPT -> stringResource(R.string.corrupt)
        Progress.UNREADABLE -> stringResource(R.string.cannot_read)
        Progress.LOST -> stringResource(R.string.lost)
        Progress.REFUSED -> stringResource(R.string.refused)
    }
}

/** The time today, the day before that. */
private fun Item.time(context: Context): String {
    // DateUtils writes PM in every language on some phones.
    if (DateUtils.isToday(time)) return DateFormat.getTimeFormat(context).format(Date(time))
    return DateUtils.formatDateTime(context, time, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH)
}

@DrawableRes
fun Item.icon(): Int = when (kind) {
    Kind.LINK -> R.drawable.ic_link_simple
    Kind.TEXT -> R.drawable.ic_clipboard_text
    Kind.FILE -> fileIcon(text)
}

fun fileIcon(name: String): Int = when (name.substringAfterLast('.', "").lowercase()) {
    "jpg", "jpeg", "png", "gif", "webp", "heic", "bmp", "svg" -> R.drawable.ic_image
    "mp4", "mkv", "mov", "avi", "webm", "3gp" -> R.drawable.ic_film_strip
    "mp3", "m4a", "wav", "flac", "ogg", "opus", "aac" -> R.drawable.ic_music_notes
    "pdf" -> R.drawable.ic_file_pdf
    "doc", "docx", "odt" -> R.drawable.ic_file_doc
    "xls", "xlsx", "ods", "csv" -> R.drawable.ic_file_xls
    "ppt", "pptx", "odp" -> R.drawable.ic_file_ppt
    "zip", "rar", "7z", "tar", "gz" -> R.drawable.ic_file_zip
    else -> R.drawable.ic_file
}
