package io.github.airtwine

import android.Manifest.permission.READ_EXTERNAL_STORAGE
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.storage.StorageManager
import android.provider.Settings
import android.util.Log
import uniffi.airtwine_ffi.SharedFolder
import java.io.File

/** The files of the phone, for the computer to look at and download, and to delete and rename if that is allowed too. */
object Storage {
    /** Before that Android has no access that would be enough for it. */
    val canChange = Build.VERSION.SDK_INT >= 30

    fun allowed(context: Context) =
        if (Build.VERSION.SDK_INT >= 30) Environment.isExternalStorageManager()
        else context.checkSelfPermission(READ_EXTERNAL_STORAGE) == PERMISSION_GRANTED

    /** Android has a page of its own for this one. Only needed since version 11. */
    fun askForAccess(context: Context) {
        if (Build.VERSION.SDK_INT < 30) return
        val own = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:${context.packageName}"))
        for (intent in listOf(own, Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))) try {
            return context.startActivity(intent)
        } catch (_: ActivityNotFoundException) {
            continue
        }
    }

    /** The phone itself and a memory card, if there is one. */
    fun folders(context: Context, change: Boolean): List<SharedFolder> {
        if (!allowed(context)) return emptyList()
        val found = ArrayList<SharedFolder>()
        for (volume in context.getSystemService(StorageManager::class.java).storageVolumes) {
            if (volume.state != Environment.MEDIA_MOUNTED && volume.state != Environment.MEDIA_MOUNTED_READ_ONLY) continue
            val folder: File = when {
                volume.isPrimary -> @Suppress("DEPRECATION") Environment.getExternalStorageDirectory()
                Build.VERSION.SDK_INT >= 30 -> volume.directory ?: continue
                else -> File("/storage/${volume.uuid ?: continue}")
            }
            val name = if (volume.isPrimary) context.getString(R.string.files_phone) else volume.getDescription(context).replace('/', ' ')
            val trash = context.getString(R.string.files_trash).takeIf { change && canChange && volume.state == Environment.MEDIA_MOUNTED }
            // The computer asks for them by name.
            val number = found.count { it.name == name || it.name.startsWith("$name ") }
            found += SharedFolder(if (number == 0) name else "$name ${number + 1}", folder.path, trash)
        }
        Log.i(TAG, "${found.size} storages for the computer")
        return found
    }
}
