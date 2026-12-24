package io.github.airtwine

import android.Manifest.permission.READ_CONTACTS
import android.Manifest.permission.READ_SMS
import android.Manifest.permission.SEND_SMS
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.database.ContentObserver
import android.database.Cursor
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.ContactsContract.CommonDataKinds.Phone
import android.provider.ContactsContract.PhoneLookup
import android.provider.Telephony.Sms
import android.telephony.PhoneNumberUtils
import android.telephony.SmsManager
import android.util.Log
import uniffi.airtwine_ffi.Inbox
import uniffi.airtwine_ffi.Person
import uniffi.airtwine_ffi.Text
import uniffi.airtwine_ffi.Texts
import uniffi.airtwine_ffi.Thread
import uniffi.airtwine_ffi.Threads
import java.util.Locale

private const val PEOPLE = 6
private const val FOUND = 100
private const val QUIET_MS = 400L

/** The text messages, for the computer. Neither side makes a copy of them. */
class Messages(private val context: Context, private val changed: () -> Unit) : Inbox {
    private val resolver = context.contentResolver
    private val names = HashMap<String, String>()
    private val main = Handler(Looper.getMainLooper())
    private val tell = Runnable { changed() }
    private var watching = false

    private val observer = object : ContentObserver(main) {
        // One message changes several times on its way.
        override fun onChange(selfChange: Boolean) {
            main.removeCallbacks(tell)
            main.postDelayed(tell, QUIET_MS)
        }
    }

    fun watch(on: Boolean) = main.post {
        val wanted = on && allowed(context)
        if (wanted == watching) return@post
        watching = wanted
        if (wanted) resolver.registerContentObserver(Sms.CONTENT_URI, true, observer) else resolver.unregisterContentObserver(observer)
    }

    override fun threads(skip: UInt, count: UInt, query: String): Threads? = read {
        // The person may have changed a name meanwhile.
        if (skip == 0u) synchronized(names) { names.clear() }
        if (query.isNotBlank()) return@read search(fold(query.trim()), query.trim())
        // All of them, but only numbers: the texts are read for what is shown.
        val latest = LinkedHashMap<Long, Long>()
        val unread = HashMap<Long, Int>()
        rows(arrayOf(Sms._ID, Sms.THREAD_ID, Sms.READ, Sms.TYPE), "${Sms.TYPE} != ${Sms.MESSAGE_TYPE_DRAFT}") { row ->
            val thread = row.getLong(1)
            latest.putIfAbsent(thread, row.getLong(0))
            if (row.getInt(2) == 0 && row.getInt(3) == Sms.MESSAGE_TYPE_INBOX) unread.merge(thread, 1, Int::plus)
            true
        }
        val some = latest.entries.drop(skip.toInt()).take(count.toInt())
        val threads = HashMap<Long, Thread>()
        if (some.isNotEmpty()) rows(MESSAGE, "${Sms._ID} IN (${some.joinToString { it.value.toString() }})") { row ->
            val thread = row.getLong(1)
            threads[thread] = thread(row, unread[thread] ?: 0)
            true
        }
        Threads(some.mapNotNull { threads[it.key] }, latest.size > skip.toInt() + some.size, emptyList())
    }

    private fun search(query: String, typed: String): Threads {
        val found = ArrayList<Thread>()
        val digits = query.filter(Char::isDigit).takeIf { it.length >= 3 }
        val people = people(typed)
        rows(MESSAGE, "${Sms.TYPE} != ${Sms.MESSAGE_TYPE_DRAFT}") { row ->
            val number = row.getString(2).orEmpty()
            val fits = query in fold(row.getString(3).orEmpty()) || query in fold(number) || digits != null && digits in number
            if (fits) found += thread(row, 0)
            found.size < FOUND
        }
        return Threads(found, false, people)
    }

    private fun thread(row: Cursor, unread: Int): Thread {
        val number = row.getString(2).orEmpty()
        return Thread(
            id = row.getLong(1).toULong(), name = name(number), number = number, text = row.getString(3).orEmpty().take(200),
            time = row.getLong(4).coerceAtLeast(0).toULong(), unread = unread.toUInt(), mine = row.getInt(5) != Sms.MESSAGE_TYPE_INBOX,
        )
    }

    override fun texts(thread: ULong, number: String, skip: UInt, count: UInt): Texts? = read {
        val id = if (thread != 0uL) thread.toLong() else threadOf(number) ?: return@read Texts(emptyList(), false)
        val some = ArrayList<Text>()
        var at = 0
        rows(MESSAGE, "${Sms.THREAD_ID} = $id AND ${Sms.TYPE} != ${Sms.MESSAGE_TYPE_DRAFT}") { row ->
            if (at++ >= skip.toInt()) {
                val type = row.getInt(5)
                some += Text(
                    id = row.getLong(0).toULong(), text = row.getString(3).orEmpty(), time = row.getLong(4).coerceAtLeast(0).toULong(),
                    mine = type != Sms.MESSAGE_TYPE_INBOX, waiting = type == Sms.MESSAGE_TYPE_OUTBOX || type == Sms.MESSAGE_TYPE_QUEUED,
                    failed = type == Sms.MESSAGE_TYPE_FAILED,
                )
            }
            // One more than wanted tells whether there are more.
            some.size <= count.toInt()
        }
        Texts(some.take(count.toInt()), some.size > count.toInt())
    }

    /** From the SIM card that the conversation already uses. Android files the message by itself. */
    override fun send(thread: ULong, number: String, text: String): Boolean {
        if (context.checkSelfPermission(SEND_SMS) != PERMISSION_GRANTED) return false
        return try {
            var card = -1
            if (thread != 0uL) rows(arrayOf(Sms.SUBSCRIPTION_ID), "${Sms.THREAD_ID} = $thread") { row ->
                card = row.getInt(0)
                false
            }
            val manager = manager(card)
            manager.sendMultipartTextMessage(number, null, manager.divideMessage(text), null, null)
            true
        } catch (err: RuntimeException) {
            Log.w(TAG, "text message not sent: $err")
            false
        }
    }

    @Suppress("DEPRECATION")
    private fun manager(card: Int): SmsManager = when {
        Build.VERSION.SDK_INT >= 31 -> context.getSystemService(SmsManager::class.java).let { if (card >= 0) it.createForSubscriptionId(card) else it }
        card >= 0 -> SmsManager.getSmsManagerForSubscriptionId(card)
        else -> SmsManager.getDefault()
    }

    private fun threadOf(number: String): Long? {
        var thread: Long? = null
        rows(arrayOf(Sms.THREAD_ID, Sms.ADDRESS), null) { row ->
            if (same(row.getString(1).orEmpty(), number)) thread = row.getLong(0)
            thread == null
        }
        return thread
    }

    @Suppress("DEPRECATION")
    private fun same(one: String, other: String) = one == other || PhoneNumberUtils.compare(one, other)

    /** The newest first, until `each` has enough. */
    private fun rows(columns: Array<String>, wanted: String?, each: (Cursor) -> Boolean) {
        resolver.query(Sms.CONTENT_URI, columns, wanted, null, "${Sms.DATE} DESC, ${Sms._ID} DESC")?.use { row ->
            while (row.moveToNext() && each(row)) Unit
        }
    }

    /** Empty when it is not in the contacts. */
    private fun name(number: String): String {
        if (number.isEmpty() || !mayLookUp()) return ""
        synchronized(names) { names[number] }?.let { return it }
        val uri = Uri.withAppendedPath(PhoneLookup.CONTENT_FILTER_URI, Uri.encode(number))
        val name = resolver.query(uri, arrayOf(PhoneLookup.DISPLAY_NAME), null, null, null)
            ?.use { row -> if (row.moveToFirst()) row.getString(0) else null }.orEmpty()
        synchronized(names) { names[number] = name }
        return name
    }

    private fun people(typed: String): List<Person> {
        if (!mayLookUp()) return emptyList()
        val uri = Uri.withAppendedPath(Phone.CONTENT_FILTER_URI, Uri.encode(typed))
        val people = ArrayList<Person>()
        resolver.query(uri, arrayOf(Phone.DISPLAY_NAME, Phone.NUMBER), null, null, null)?.use { row ->
            while (row.moveToNext() && people.size < PEOPLE) {
                val number = row.getString(1) ?: continue
                // Many contacts are there twice, once from the SIM card or another app.
                if (people.none { same(it.number, number) }) people += Person(row.getString(0).orEmpty(), number)
            }
        }
        return people
    }

    private fun mayLookUp() = context.checkSelfPermission(READ_CONTACTS) == PERMISSION_GRANTED

    private fun <T> read(how: () -> T): T? = if (!allowed(context)) null else try {
        how()
    } catch (err: RuntimeException) {
        Log.w(TAG, "the text messages cannot be read", err)
        null
    }

    companion object {
        private val MESSAGE = arrayOf(Sms._ID, Sms.THREAD_ID, Sms.ADDRESS, Sms.BODY, Sms.DATE, Sms.TYPE)

        /** What to ask the person for. Without the contacts there are only numbers. */
        val PERMISSIONS = arrayOf(READ_SMS, SEND_SMS, READ_CONTACTS)

        fun allowed(context: Context) = context.checkSelfPermission(READ_SMS) == PERMISSION_GRANTED

        /** So that "ISPARTA", "Isparta" and "ısparta" are the same. */
        fun fold(text: String) = text.lowercase(Locale.ROOT).replace("\u0307", "").replace('ı', 'i')
    }
}
