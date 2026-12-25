package io.github.airtwine

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import android.os.Build
import android.provider.Settings.Global
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.util.Log
import androidx.core.content.edit
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import uniffi.airtwine_ffi.newSecret
import java.io.File
import java.io.IOException
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private const val KEY = "airtwine"
private const val AES = "AES/GCM/NoPadding"
private const val IV = 12
private const val KEEP_ITEMS = 300

/** Everything that stays on the phone between two starts. */
class Store(private val context: Context) {
    private val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)

    fun lastSeen(computer: String) = prefs.getLong("seen-$computer", 0)
    fun saw(computer: String) = prefs.edit { putLong("seen-$computer", System.currentTimeMillis()) }

    /** When the person, or a start of the phone, last wanted the link. */
    fun wanted() = prefs.edit { putLong("wanted", System.currentTimeMillis()) }

    /**
     * Whether the person has ended the app since then, in the list of running apps for example. Android starts it
     * again all the same, because it may read notifications. Before Android 11 there is no way to know.
     */
    fun closedByPerson(): Boolean {
        if (Build.VERSION.SDK_INT < 30) return false
        // An update ends the app too, and nobody meant that.
        val updated = context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime
        val wanted = maxOf(prefs.getLong("wanted", 0), updated)
        val ends = context.getSystemService(ActivityManager::class.java).getHistoricalProcessExitReasons(null, 0, 0)
        return ends.any { it.timestamp > wanted && it.reason in setOf(ApplicationExitInfo.REASON_USER_REQUESTED, ApplicationExitInfo.REASON_USER_STOPPED) }
    }

    /** The identity of this phone. A thief of the file alone gets nothing: its key never leaves the chip. */
    fun secret(): ByteArray {
        val file = file("key")
        read(file)?.takeIf { it.size > IV }?.let { saved ->
            try {
                val cipher = Cipher.getInstance(AES)
                cipher.init(Cipher.DECRYPT_MODE, chipKey(), GCMParameterSpec(128, saved, 0, IV))
                return cipher.doFinal(saved, IV, saved.size - IV)
            } catch (err: GeneralSecurityException) {
                // Happens when the phone was reset or moved. The computers have to be added again.
                Log.w(TAG, "the key cannot be read any more", err)
            }
        }
        val secret = newSecret()
        val cipher = Cipher.getInstance(AES)
        cipher.init(Cipher.ENCRYPT_MODE, chipKey())
        write(file, cipher.iv + cipher.doFinal(secret))
        file("devices").delete()
        return secret
    }

    private fun chipKey(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(KEY, null) as? SecretKey)?.let { return it }
        val wanted = KeyGenParameterSpec.Builder(
            KEY, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            .apply { init(wanted) }
            .generateKey()
    }

    fun devices(): ByteArray = read(file("devices")) ?: ByteArray(0)

    fun saveDevices(bytes: ByteArray) = write(file("devices"), bytes)

    /** Cheap enough to decide at boot whether there is anyone to connect to. */
    val hasDevices get() = file("devices").baseFile.length() > 0

    var settings: Settings
        get() = Settings(
            name = prefs.getString("name", null) ?: phoneName(),
            look = Look.entries.find { it.name == prefs.getString("look", null) } ?: Look.DARK,
            computer = prefs.getString("computer", null),
            notices = prefs.getBoolean("notices", true),
            music = prefs.getBoolean("music", true),
            calls = prefs.getBoolean("calls", true),
            photos = prefs.getBoolean("photos", false),
            files = prefs.getBoolean("files", false),
            changeFiles = prefs.getBoolean("changeFiles", false),
            computerMusic = prefs.getBoolean("computerMusic", true),
            smallSound = prefs.getBoolean("smallSound", false),
            batteryAlerts = prefs.getBoolean("batteryAlerts", true),
            lockFolders = prefs.getBoolean("lockFolders", true),
            batteryHigh = prefs.getBoolean("batteryHigh", false),
            pointerSpeed = prefs.getFloat("pointerSpeed", 1.4f),
            talkMinutes = prefs.getInt("talkMinutes", 0),
        )
        set(value) = prefs.edit {
            putString("name", value.name)
            putString("look", value.look.name)
            putString("computer", value.computer)
            putBoolean("notices", value.notices)
            putBoolean("music", value.music)
            putBoolean("calls", value.calls)
            putBoolean("photos", value.photos)
            putBoolean("files", value.files)
            putBoolean("changeFiles", value.changeFiles)
            putBoolean("computerMusic", value.computerMusic)
            putBoolean("smallSound", value.smallSound)
            putBoolean("batteryAlerts", value.batteryAlerts)
            putBoolean("lockFolders", value.lockFolders)
            putBoolean("batteryHigh", value.batteryHigh)
            putFloat("pointerSpeed", value.pointerSpeed)
            putInt("talkMinutes", value.talkMinutes)
        }

    /** The alarm volume from before the phone was made to ring, in case the app dies meanwhile. */
    var volumeBefore: Int?
        get() = prefs.getInt("volume", -1).takeIf { it >= 0 }
        set(value) = prefs.edit(commit = true) { putInt("volume", value ?: -1) }

    /** The end of the time without interruptions, or 0. */
    var focusUntil: Long
        get() = prefs.getLong("focusUntil", 0)
        set(value) = prefs.edit { putLong("focusUntil", value) }

    /** Whether it was us who turned on Do Not Disturb. */
    var focusMine: Boolean
        get() = prefs.getBoolean("focusMine", false)
        set(value) = prefs.edit { putBoolean("focusMine", value) }

    private fun phoneName() =
        Global.getString(context.contentResolver, Global.DEVICE_NAME)?.takeIf { it.isNotBlank() } ?: Build.MODEL

    /** What the common box keeps. */
    fun shelf(): ByteArray = read(file("shelf-list")) ?: ByteArray(0)

    fun saveShelf(bytes: ByteArray) = write(file("shelf-list"), bytes)

    fun items(): List<Item> = try {
        val list = JSONArray(read(file("items"))?.decodeToString() ?: "[]")
        List(list.length()) { item(list.getJSONObject(it)) }
    } catch (err: JSONException) {
        Log.w(TAG, "the list is damaged", err)
        emptyList()
    } catch (err: IllegalArgumentException) {
        Log.w(TAG, "the list is from a newer version", err)
        emptyList()
    }

    fun saveItems(items: List<Item>) {
        val list = JSONArray()
        for (item in items.take(KEEP_ITEMS)) {
            list.put(
                JSONObject()
                    .put("id", item.id).put("computer", item.computer).put("time", item.time)
                    .put("incoming", item.incoming).put("kind", item.kind.name).put("text", item.text)
                    .put("size", item.size).put("done", item.done).put("progress", item.progress.name)
                    .put("uri", item.uri),
            )
        }
        write(file("items"), list.toString().encodeToByteArray())
    }

    private fun item(from: JSONObject): Item {
        val progress = Progress.valueOf(from.getString("progress"))
        return Item(
            id = from.getString("id"),
            computer = from.getString("computer"),
            time = from.getLong("time"),
            incoming = from.getBoolean("incoming"),
            kind = Kind.valueOf(from.getString("kind")),
            text = from.getString("text"),
            size = from.getLong("size"),
            done = from.getLong("done"),
            // The app was closed in the middle of it.
            progress = if (progress.active) Progress.LOST else progress,
            uri = from.optString("uri").ifEmpty { null },
        )
    }

    private fun file(name: String) = AtomicFile(File(context.filesDir, name))

    private fun read(file: AtomicFile): ByteArray? = try {
        file.readFully()
    } catch (_: IOException) {
        null
    }

    private fun write(file: AtomicFile, bytes: ByteArray) {
        val out = try {
            file.startWrite()
        } catch (err: IOException) {
            Log.w(TAG, "not saved", err)
            return
        }
        try {
            out.write(bytes)
            file.finishWrite(out)
        } catch (err: IOException) {
            Log.w(TAG, "not saved", err)
            file.failWrite(out)
        }
    }
}
