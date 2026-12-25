package io.github.airtwine

import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaScannerConnection
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.Uri
import android.net.wifi.WifiManager
import android.os.BatteryManager
import android.os.Build
import android.util.Log
import android.util.LruCache
import android.widget.Toast
import androidx.annotation.StringRes
import androidx.core.content.FileProvider
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.conflate
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.airtwine_ffi.BatteryAlert
import uniffi.airtwine_ffi.Call
import uniffi.airtwine_ffi.Computer
import uniffi.airtwine_ffi.Ending
import uniffi.airtwine_ffi.FileState
import uniffi.airtwine_ffi.Link
import uniffi.airtwine_ffi.LinkEvent
import uniffi.airtwine_ffi.LinkException
import uniffi.airtwine_ffi.LinkFolders
import uniffi.airtwine_ffi.LinkListener
import uniffi.airtwine_ffi.Listing
import uniffi.airtwine_ffi.Media
import uniffi.airtwine_ffi.MediaAction
import uniffi.airtwine_ffi.Notice
import uniffi.airtwine_ffi.PairingProblem
import uniffi.airtwine_ffi.Route
import uniffi.airtwine_ffi.ShelfEntry
import uniffi.airtwine_ffi.Tile
import uniffi.airtwine_ffi.Transfer
import uniffi.airtwine_ffi.batteryAlert
import java.io.File
import java.io.IOException
import kotlin.random.Random
import kotlin.random.nextULong
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

private val LOOK_AROUND = 30.seconds
private const val EVERYTHING = ""
private val LOOK_AGAIN = listOf(2.seconds, 8.seconds)
private val RETRIES = listOf(1.seconds, 3.seconds, 8.seconds)
private const val MUSIC = "\u0000music"
private const val CALL = "\u0000call"
/** Pictures that every Windows can put into its clipboard. */
private const val MAX_OUTPUT = 100_000
private val PICTURES = setOf("png", "jpg", "jpeg", "bmp", "gif")

/** The one place that talks to the link. Lives as long as the process. */
class Hub(private val app: App) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val store = Store(app)
    private val opening = Mutex()
    private var link: Link? = null
    private val events = Channel<LinkEvent>(Channel.UNLIMITED)
    private val saving = Channel<Unit>(Channel.CONFLATED)
    /** What the computers do not know yet, by notification. The newest state of each is enough. */
    private val news = LinkedHashMap<String, suspend (String) -> Unit>()
    /** The last one of each, so that nothing old is tried again after it. */
    private val latest = LinkedHashMap<String, suspend (String) -> Unit>()
    private val moreNews = Channel<Unit>(Channel.CONFLATED)
    /** What was said last about each notification, and the time of it that the computers know. */
    private val told = HashMap<String, Told>()

    private class Told(val content: Int, val time: ULong)

    private val phoneMedia = PhoneMedia(app, ::musicHere)
    val computerMedia = ComputerMedia(app) { shown, action, value -> command(shown, shown.player.id, action, value) }
    val calls = Calls(app, ::callChanged)
    private var hearing: Job? = null
    private val quiet = Focus(app, store) { until -> current.update { it.copy(focusUntil = until) } }
    private var myMusic = Playing(Media(emptyList(), null))
    /** The pictures that each computer has already. */
    private val covers = HashMap<String, ArrayDeque<ULong>>()
    /** What each computer knows about the call that goes on. Nothing while it is unsure, after a break. */
    private val toldCalls = HashMap<String, Call?>()
    @Volatile
    private var calling = Calls.OFF
    private val batteries = HashMap<String, Computer>()
    private val pictureCache = LruCache<String, Bitmap>(16)
    private val pictures = File(app.cacheDir, "clipboard")

    private val current = MutableStateFlow(State(settings = store.settings, items = store.items()))
    val state = current.asStateFlow()

    private val shown = MutableSharedFlow<Int>(extraBufferCapacity = 4, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    /** Short messages for the open screen. */
    val messages = shown.asSharedFlow()

    /** Whether the main screen is in front. Android then allows more, and notifications are not needed. */
    @Volatile
    var visible = false

    private var silence: Job? = null
    private val album = Gallery(app)

    /** Takes the volume keys while the remote control for slides is open. `true` is louder. */
    var volumeKeys: ((Boolean) -> Unit)? = null

    val hasDevices get() = store.hasDevices
    val closedByPerson get() = store.closedByPerson()

    fun wanted() = store.wanted()

    private var scanning: Scan? = null

    /** The document that is being scanned, or a new one. */
    fun scan() = scanning ?: Scan(app).also { scanning = it }

    fun endScan() {
        scanning?.close()
        scanning = null
    }

    init {
        scope.launch { for (event in events) handle(event) }
        scope.launch { for (more in moreNews) spread() }
        scope.launch {
            for (change in saving) {
                store.saveItems(state.value.items)
                delay(500.milliseconds)
            }
        }
    }

    /** Opens the link if that has not happened yet. Throws [LinkException]. */
    suspend fun link(): Link = opening.withLock {
        link ?: open().also { opened ->
            link = opened
            current.update { it.copy(ready = true, computers = opened.computers()) }
            showLink()
            lookAgain()
            watchBattery()
            watchNetwork()
            lookAround()
            musicChanged()
            calls
            quiet.resume()
            opened.showAlbum(album.takeIf { state.value.settings.photos })
            shareFiles()
            events.trySend(LinkEvent.ShelfChanged)
        }
    }

    /** Battery saver may have let the app onto the network only after the link was opened. */
    private fun lookAgain() {
        scope.launch {
            for (pause in LOOK_AGAIN) {
                delay(pause)
                if (state.value.computers.none { it.online }) link?.networkChanged(true)
            }
        }
    }

    /** Nobody should be linked without knowing. Also there when Android does not allow [LinkService]. */
    private fun showLink() {
        scope.launch {
            state.map { if (it.computers.isEmpty()) null else LinkNotice.of(it) }.distinctUntilChanged().conflate().collect {
                if (it == null) Notices.linkOver(app) else Notices.updateLink(app, it)
                delay(1.seconds)
            }
        }
    }

    fun start() {
        scope.launch { attempt { link() } }
    }

    private suspend fun open(): Link = withContext(Dispatchers.IO) {
        Native.install(app)
        Link.open(
            secret = store.secret(),
            devices = store.devices(),
            name = state.value.settings.name,
            app = BuildConfig.VERSION_NAME,
            folders = LinkFolders(downloads.path, pictures.apply { deleteRecursively() }.path, File(app.filesDir, "shelf").path),
            shelfItems = store.shelf(),
            listener = object : LinkListener {
                override fun onEvent(event: LinkEvent) {
                    events.trySend(event)
                }
            },
        )
    }

    // ---- What the person does ----

    fun pair(code: String) {
        scope.launch {
            attempt {
                val digits = link().pair(code)
                current.update { it.copy(pairing = digits) }
                lookAround()
            }
        }
    }

    fun stopPairing() {
        link?.stopPairing()
        current.update { it.copy(pairing = null) }
    }

    fun forget(computer: String) {
        scope.launch { attempt { link().forget(computer) } }
    }

    fun change(settings: Settings) {
        val old = state.value.settings
        val renamed = settings.name != old.name
        store.settings = settings
        current.update { it.copy(settings = settings) }
        if (renamed) scope.launch { attempt { link().setName(settings.name) } }
        if (settings.music != old.music) musicChanged()
        if (settings.calls != old.calls) callChanged(calling)
        if (settings.files != old.files || settings.changeFiles != old.changeFiles) shareFiles()
        if (settings.photos != old.photos) link?.showAlbum(album.takeIf { settings.photos })
        if (settings.computerMusic != old.computerMusic || settings.computer != old.computer) showMusic()
        if (settings.smallSound != old.smallSound) state.value.hearing?.let(::hear)
    }

    /** Also when the permission or a memory card came or went. */
    fun shareFiles() {
        val settings = state.value.settings
        link?.shareFolders(if (settings.files) Storage.folders(app, settings.changeFiles) else emptyList())
    }

    fun shareNotices(on: Boolean) {
        change(state.value.settings.copy(notices = on))
        noticesChanged()
    }

    // ---- Notifications ----

    val wantsNotices get() = state.value.settings.notices && state.value.computers.isNotEmpty()

    fun noticePosted(notice: Notice) {
        // Apps often post the same thing again, for example when another message arrives.
        val content = notice.content()
        val same = synchronized(news) {
            (told[notice.key]?.content == content).also { if (!it) told[notice.key] = Told(content, notice.time) }
        }
        if (!same) tell(notice.key) { computer -> link().sendNotice(computer, notice) }
    }

    fun noticeGone(key: String, time: Long) {
        val known = synchronized(news) { told.remove(key) }
        if (known != null) tell(key) { computer -> link().noticeGone(computer, key, time.toULong()) }
    }

    /** Everything again, for a computer that was away or after the permission came or went. */
    fun noticesChanged() {
        if (state.value.computers.isEmpty()) return
        tell(EVERYTHING) { computer ->
            val listener = NoticeListener.running
            // Android has not let it look yet. An empty list would be wrong, and the right one follows.
            if (state.value.settings.notices && listener == null && NoticeListener.allowed(app)) return@tell
            val all = if (state.value.settings.notices) listener?.all().orEmpty() else emptyList()
            link().sendNotices(computer, all)
            synchronized(news) { for (notice in all) told[notice.key] = Told(notice.content(), notice.time) }
        }
    }

    /** Whether a computer that knows the notification from [time] has seen all of it. It may have been posted again since. */
    fun isKnown(key: String, time: Long) = synchronized(news) { told[key]?.let { it.time.toLong() <= time } == true }

    private fun Notice.content() = listOf(title, text, canReply, lines, picture.contentHashCode()).hashCode()

    private fun tell(key: String, send: suspend (String) -> Unit) {
        synchronized(news) {
            if (key == EVERYTHING) {
                news.clear()
                latest.clear()
            } else {
                news.remove(key)
            }
            news[key] = send
            latest[key] = send
            if (latest.size > 200) latest.remove(latest.keys.first())
        }
        moreNews.trySend(Unit)
    }

    // ---- Music and calls ----

    /** The permission or the wish for it came or went. */
    fun musicChanged() = phoneMedia.set(state.value.settings.music && NoticeListener.running != null)

    private fun musicHere(media: Media) {
        synchronized(news) { myMusic = Playing(media) }
        if (state.value.computers.isNotEmpty()) tell(MUSIC, ::sendMusic)
    }

    private suspend fun sendMusic(computer: String) {
        val media = synchronized(news) {
            val known = covers.getOrPut(computer) { ArrayDeque() }
            val now = myMusic.aged()
            now.copy(
                players = now.players.map { player ->
                    if (player.coverId == 0uL) return@map player
                    if (player.coverId in known) return@map player.copy(cover = ByteArray(0))
                    known.addLast(player.coverId)
                    if (known.size > 8) known.removeFirst()
                    player
                },
            )
        }
        try {
            link().sendMedia(computer, media)
        } catch (err: LinkException) {
            synchronized(news) { covers.remove(computer) }
            throw err
        }
    }

    private fun callChanged(call: Call) {
        calling = call
        if (state.value.computers.isNotEmpty()) tell(CALL, ::sendCall)
    }

    private suspend fun sendCall(computer: String) {
        val call = calling.takeIf { state.value.settings.calls } ?: Calls.OFF
        synchronized(toldCalls) {
            if (computer !in toldCalls && !call.on || toldCalls[computer] == call) return
            if (call.on) toldCalls[computer] = call else toldCalls.remove(computer)
        }
        link().sendCall(computer, call)
    }

    /** A button for what plays on a computer. */
    fun command(shown: Shown, player: String, action: MediaAction, value: Long = 0) {
        scope.launch { attempt { link().sendMediaCommand(shown.computer, player, action, value.toULong()) } }
    }

    // ---- The computer itself ----

    /** It stops by itself when it hears nothing for a while, so this says it again and again. */
    suspend fun watchHealth(computer: String) {
        try {
            while (true) {
                try {
                    link().watchHealth(computer, true)
                } catch (err: LinkException) {
                    if (err is LinkException.Unsupported) return say(R.string.computer_too_old)
                    Log.i(TAG, "nobody measures: ${err::class.simpleName}")
                }
                delay(4.seconds)
            }
        } finally {
            current.update { it.copy(health = null) }
            scope.launch { runCatching { link().watchHealth(computer, false) } }
        }
    }

    suspend fun look(computer: String, path: String): Result<Listing> = try {
        Result.success(link().list(computer, path))
    } catch (err: CancellationException) {
        throw err
    } catch (err: Exception) {
        Result.failure(err)
    }

    @StringRes
    suspend fun fetch(computer: String, path: String): Int = outcome {
        link().fetch(computer, path)
        R.string.fetching
    }

    fun lock(computer: String) {
        scope.launch {
            say(outcome { link().lock(computer); R.string.locked })
        }
    }

    /** Plays here what a computer plays. Nothing ends it. */
    fun hear(computer: String?) {
        hearing?.cancel()
        current.update { it.copy(hearing = computer) }
        if (computer == null) return
        hearing = scope.launch {
            try {
                Speaker(app).run(stop = { hear(null) }) {
                    try {
                        val small = state.value.settings.smallSound
                        val far = state.value.computers.find { it.id == computer }?.route != Route.LOCAL
                        Hearing(link().listen(computer, small), far)
                    } catch (_: LinkException.Offline) {
                        null
                    }
                }
            } catch (err: LinkException) {
                say(why(err))
            }
            // Not reached when somebody else ended it, who says what is next.
            current.update { it.copy(hearing = null) }
        }
    }

    /** Some time without interruptions, here and on the computers. 0 minutes end it. */
    fun focus(minutes: Int) {
        quiet.set(if (minutes > 0) System.currentTimeMillis() + minutes * 60_000L else 0)
        scope.launch {
            for (computer in state.value.computers) if (computer.online) attempt { link().sendFocus(computer.id, (minutes * 60).toUInt()) }
        }
    }

    /** Lets the computer ring, until someone there says that they found it. */
    fun seek(computer: String, on: Boolean) {
        silence?.cancel()
        current.update { it.copy(seeking = computer.takeIf { on }) }
        scope.launch {
            val problem = outcome { link().ring(computer, on); 0 }
            if (problem != 0) {
                say(problem)
                current.update { it.copy(seeking = null) }
            }
        }
        // It gives up by itself then.
        if (on) silence = scope.launch {
            delay(2.minutes)
            current.update { it.copy(seeking = null) }
        }
    }

    fun lastSeen(computer: String) = store.lastSeen(computer)

    // ---- The buttons ----

    fun press(computer: String, tile: Tile, values: List<String> = emptyList()) {
        val run = Run(Random.nextULong(), computer, tile.label)
        // Only commands have something to say. The others are done at once.
        current.update { it.copy(run = run.takeIf { tile.talks }) }
        scope.launch {
            val problem = outcome { link().pressTile(computer, tile.id, values, run.id); 0 }
            if (problem != 0) {
                say(problem)
                if (state.value.run?.id == run.id) closeRun()
            }
        }
    }

    fun stopRun(run: Run) {
        scope.launch { attempt { link().stopRun(run.computer, run.id) } }
    }

    /** It goes on, only nobody looks any more. */
    fun closeRun() = current.update { it.copy(run = null) }

    private fun output(event: LinkEvent.Output) {
        current.update { state ->
            val run = state.run?.takeIf { it.id == event.run } ?: return@update state
            state.copy(run = run.copy(text = (run.text + event.text).takeLast(MAX_OUTPUT), ending = event.ending))
        }
        // The buttons without a window only speak up when something is wrong.
        if (event.ending == Ending.FAILED && state.value.run?.id != event.run) say(R.string.failed_there)
    }

    private fun musicThere(computer: String, media: Media?) {
        val old = state.value.shown.find { it.computer == computer }
        val rest = state.value.shown.filter { it.computer != computer }
        val now = media?.takeIf { it.players.isNotEmpty() }?.let {
            for (player in it.players) if (player.cover.isNotEmpty()) {
                val picture = BitmapFactory.decodeByteArray(player.cover, 0, player.cover.size) ?: continue
                pictureCache.put("$computer ${player.coverId}", picture)
            }
            val covers = it.players.map { player -> player.coverId }.distinct()
                .mapNotNull { id -> pictureCache.get("$computer $id")?.let { picture -> id to picture } }.toMap()
            Shown(computer, state.value.nameOf(computer), Playing(it), covers)
        }
        if (old == null && now == null) return
        current.update { it.copy(shown = rest + listOfNotNull(now)) }
        showMusic()
    }

    /** On the lock screen. The computer in use comes first, then whichever plays. */
    private fun showMusic() {
        val state = state.value
        val best = state.shown.sortedWith(compareBy({ !it.player.playing }, { it.computer != state.computer?.id })).firstOrNull()
        scope.launch(Dispatchers.Main) { computerMedia.show(best.takeIf { state.settings.computerMusic }) }
    }

    private fun checkBattery(computer: Computer) {
        val before = batteries.put(computer.id, computer)
        val alert = batteryAlert(before, computer) ?: return
        val settings = state.value.settings
        // Laptops are full most of the time, so that is no news.
        val wanted = alert == BatteryAlert.LOW || alert == BatteryAlert.HIGH && settings.batteryHigh
        if (settings.batteryAlerts && wanted) Notices.battery(app, computer, low = alert == BatteryAlert.LOW)
    }

    /** One after the other, so that nothing old overtakes something new. */
    private suspend fun spread() {
        while (true) {
            val (key, send) = synchronized(news) { news.entries.firstOrNull()?.toPair()?.also { news.remove(it.first) } } ?: return
            coroutineScope {
                for (computer in state.value.computers.filter { it.online }) launch {
                    try {
                        send(computer.id)
                    } catch (err: LinkException) {
                        Log.i(TAG, "notification not delivered: ${err::class.simpleName}")
                        if (err is LinkException.Offline || err is LinkException.Failed) retry(key, send, computer.id)
                    }
                }
            }
        }
    }

    /** The way there may just have changed. A computer that is really away gets everything when it is back. */
    private fun retry(key: String, send: suspend (String) -> Unit, computer: String) {
        scope.launch {
            for (pause in RETRIES) {
                delay(pause)
                // Something newer about it is on its way, or was.
                if (synchronized(news) { latest[key] !== send }) return@launch
                try {
                    return@launch send(computer)
                } catch (err: LinkException) {
                    Log.i(TAG, "notification still not delivered: ${err::class.simpleName}")
                }
            }
        }
    }

    /** Returns what to tell the person. */
    @StringRes
    suspend fun sendText(computer: String, text: String): Int {
        // A lone web address opens on the computer, anything else lands in its clipboard.
        val address = text.trim().takeIf { isAddress(it) }
        val outcome = outcome {
            val arrived = if (address != null) link().sendLink(computer, address) else link().sendText(computer, text)
            val kind = if (address != null) Kind.LINK else Kind.TEXT
            add(item(computer, incoming = false, kind, address ?: text))
            if (arrived) R.string.sent else R.string.queued
        }
        return outcome
    }

    /** The files are taken over. Returns a problem to tell the person about, if there is one. */
    fun sendFiles(computer: String, files: List<Outgoing>, clipboard: Boolean = false) {
        scope.launch(Dispatchers.IO) {
            for (file in files) {
                val ready = try {
                    file.seekable(app)
                } catch (err: IOException) {
                    Log.w(TAG, "cannot copy ${file.name}", err)
                    say(R.string.cannot_read)
                    continue
                }
                attempt {
                    val link = link()
                    val picture = clipboard && ready.name.substringAfterLast('.').lowercase() in PICTURES
                    link.sendFile(computer, ready.file.detachFd(), ready.name, ready.size.toULong(), ready.modified.toULong(), picture)
                }
            }
        }
    }

    // ---- The common box ----

    /** Whether it is in there now. If not, the person is told why. */
    suspend fun shelveNote(text: String): Boolean {
        val problem = outcome { link().shelveNote(text); 0 }
        if (problem != 0) say(problem)
        return problem == 0
    }

    /** The files are taken over. */
    fun shelveFiles(files: List<Outgoing>) {
        scope.launch(Dispatchers.IO) {
            for (file in files) attempt { link().shelveFile(file.file.detachFd(), file.name) }
        }
    }

    fun fetchShelved(entry: ShelfEntry) {
        scope.launch { attempt { link().fetchShelved(entry.id) } }
    }

    fun pinShelved(entry: ShelfEntry, on: Boolean) {
        scope.launch { attempt { link().pinShelved(entry.id, on) } }
    }

    fun removeShelved(entry: ShelfEntry) {
        scope.launch { attempt { link().removeShelved(entry.id) } }
    }

    fun saveShelved(entry: ShelfEntry) {
        scope.launch {
            say(outcome {
                val path = link().saveShelved(entry.id, downloads.path)
                MediaScannerConnection.scanFile(app, arrayOf(path), null, null)
                R.string.shelf_kept
            })
        }
    }

    fun cancel(item: Item) {
        link?.cancel(item.id)
    }

    fun allowRelay(item: Item) {
        link?.allowRelay(item.id)
    }

    fun remove(item: Item) = changeItems { list -> list.filter { it.id != item.id } }

    /** The person found the phone, or nobody did for a while. */
    fun stopRinging(tell: Boolean) {
        val computer = state.value.ringing ?: return
        app.ringer.stop()
        current.update { it.copy(ringing = null) }
        if (tell) scope.launch { runCatching { link().ring(computer, false) } }
    }

    fun say(@StringRes message: Int) {
        shown.tryEmit(message)
    }

    private suspend fun attempt(work: suspend () -> Unit) {
        val problem = outcome { work(); 0 }
        if (problem != 0) say(problem)
    }

    private suspend fun outcome(work: suspend () -> Int): Int = try {
        work()
    } catch (err: CancellationException) {
        throw err
    } catch (err: Exception) {
        why(err)
    }

    @StringRes
    fun why(err: Throwable): Int {
        if (err !is LinkException) {
            Log.w(TAG, "that did not work", err)
            return R.string.failed
        }
        Log.w(TAG, "that did not work: ${err::class.simpleName} ${err.message}")
        return when (err) {
            is LinkException.Offline -> R.string.offline
            is LinkException.TooLong -> R.string.too_long
            is LinkException.BadCode -> R.string.bad_code
            is LinkException.BadLink -> R.string.bad_link
            is LinkException.NotPaired -> R.string.not_paired
            is LinkException.NotAllowed -> R.string.allow_there
            is LinkException.NotFound -> R.string.not_there
            is LinkException.Unsupported -> R.string.computer_too_old
            is LinkException.Failed -> R.string.failed
        }
    }

    // ---- What happens on the link ----

    private suspend fun handle(event: LinkEvent) {
        when (event) {
            is LinkEvent.ShelfSaved -> store.saveShelf(event.items)
            is LinkEvent.ShelfChanged -> {
                val shelf = link().shelf()
                current.update { it.copy(shelf = shelf) }
            }
            is LinkEvent.Saved -> {
                store.saveDevices(link().savedDevices())
                refresh()
                if (state.value.pairing != null) {
                    current.update { it.copy(pairing = null) }
                    change(state.value.settings.copy(computer = event.computer))
                    say(R.string.paired)
                    LinkService.start(app)
                }
            }
            is LinkEvent.PairingFailed -> {
                current.update { it.copy(pairing = null) }
                say(
                    when (event.why) {
                        PairingProblem.UNREACHABLE -> R.string.pair_unreachable
                        PairingProblem.BAD_CODE -> R.string.pair_expired
                        PairingProblem.DECLINED -> R.string.pair_declined
                        PairingProblem.NO_ANSWER -> R.string.pair_no_answer
                    },
                )
            }
            is LinkEvent.Removed -> {
                if (event.byComputer) say(R.string.removed_by_computer)
                musicThere(event.computer, null)
                current.update { it.copy(boards = it.boards - event.computer) }
                store.saveDevices(link().savedDevices())
                changeItems { list -> list.filter { it.computer != event.computer } }
                refresh()
                if (state.value.computers.isEmpty()) LinkService.stop(app)
            }
            is LinkEvent.Online -> {
                Log.i(TAG, "online after ${event.awayMs} ms")
                refresh()
                noticesChanged()
                synchronized(news) { covers.remove(event.computer) }
                tell(MUSIC, ::sendMusic)
                synchronized(toldCalls) { if (event.computer in toldCalls) toldCalls[event.computer] = null }
                tell(CALL, ::sendCall)
                val left = (store.focusUntil - System.currentTimeMillis()) / 1000
                if (left > 0) scope.launch { attempt { link().sendFocus(event.computer, left.toUInt()) } }
            }
            is LinkEvent.Focus -> quiet.set(if (event.seconds > 0u) System.currentTimeMillis() + event.seconds.toLong() * 1000 else 0)
            is LinkEvent.AnswerCall -> if (state.value.settings.calls) calls.answer(event.accept)
            is LinkEvent.Offline -> {
                Log.i(TAG, "offline: ${event.reason}")
                store.saw(event.computer)
                refresh()
                lookAround()
                musicThere(event.computer, null)
                current.update { state ->
                    val run = state.run
                    val lost = run != null && run.computer == event.computer && run.ending == null
                    state.copy(slides = null, health = null, seeking = state.seeking.takeIf { it != event.computer }, run = if (lost) run.copy(ending = Ending.FAILED) else run)
                }
            }
            is LinkEvent.RouteChanged -> {
                Log.i(TAG, "route ${event.route}, ${event.rttMs} ms")
                refresh()
            }
            is LinkEvent.Battery -> {
                refresh()
                state.value.computers.find { it.id == event.computer }?.let(::checkBattery)
            }
            is LinkEvent.Board -> current.update {
                it.copy(boards = it.boards + (event.computer to Board(event.pages, it.boards[event.computer]?.front.orEmpty())))
            }
            is LinkEvent.ShowPage -> current.update {
                val board = it.boards[event.computer] ?: Board(emptyList())
                it.copy(boards = it.boards + (event.computer to board.copy(front = event.page)))
            }
            is LinkEvent.Output -> output(event)
            is LinkEvent.Health -> current.update { it.copy(health = event.computer to event.health) }
            is LinkEvent.Slides -> current.update {
                it.copy(slides = Slides(event.computer, event.on, event.number.toInt(), event.count.toInt(), event.notes))
            }
            is LinkEvent.Media -> musicThere(event.computer, event.media)
            is LinkEvent.MediaCommand -> if (state.value.settings.music) {
                phoneMedia.command(event.player, event.action, event.value.toLong())
            }
            is LinkEvent.Ring -> if (event.on) {
                current.update { it.copy(ringing = event.computer) }
                app.ringer.start(state.value.nameOf(event.computer))
            } else {
                stopRinging(tell = false)
                if (state.value.seeking == event.computer) {
                    current.update { it.copy(seeking = null) }
                    say(R.string.sought)
                }
            }
            is LinkEvent.Link -> {
                add(item(event.computer, incoming = true, Kind.LINK, event.url))
                Notices.link(app, event.url, visible)
            }
            is LinkEvent.Text -> {
                copy(event.text)
                // What is copied on the computer all day long would only be in the way here.
                if (event.auto) return
                add(item(event.computer, incoming = true, Kind.TEXT, event.text))
                if (visible) {
                    say(R.string.copied)
                } else if (Build.VERSION.SDK_INT < 33) {
                    // Newer versions of Android show what was copied by themselves.
                    withContext(Dispatchers.Main) { Toast.makeText(app, R.string.copied, Toast.LENGTH_SHORT).show() }
                }
            }
            is LinkEvent.File -> file(event.transfer)
            is LinkEvent.DismissNotice -> NoticeListener.running?.dismiss(event.key, event.time.toLong())
            is LinkEvent.NoticeReply -> if (NoticeListener.running?.reply(event.key, event.text) != true) {
                attempt { link().noticeReplyFailed(event.computer, event.key, 0u) }
            }
        }
    }

    private suspend fun refresh() {
        val computers = link().computers()
        current.update { it.copy(computers = computers) }
    }

    private fun file(transfer: Transfer) {
        val state = transfer.state
        if (transfer.clipboard) return picture(state)
        val known = current.value.items.find { it.id == transfer.id }
        val item = Item(
            id = transfer.id,
            computer = transfer.computer,
            time = known?.time ?: System.currentTimeMillis(),
            incoming = transfer.incoming,
            kind = Kind.FILE,
            text = transfer.name,
            size = transfer.size.toLong(),
            done = transfer.done.toLong(),
            progress = when (state) {
                FileState.Waiting -> Progress.WAITING
                FileState.NeedsConsent -> Progress.NEEDS_CONSENT
                FileState.Running -> Progress.RUNNING
                is FileState.Finished -> Progress.DONE
                FileState.Cancelled -> Progress.CANCELLED
                FileState.NotSaved -> Progress.NOT_SAVED
                FileState.Corrupt -> Progress.CORRUPT
                FileState.Unreadable -> Progress.UNREADABLE
                FileState.Lost -> Progress.LOST
                FileState.Refused -> Progress.REFUSED
            },
        )
        if (known == null) add(item) else changeItems { list -> list.map { if (it.id == item.id) item else it } }
        val path = (state as? FileState.Finished)?.path ?: return
        // Puts it into the gallery and gives an address that other apps may open.
        MediaScannerConnection.scanFile(app, arrayOf(path), null) { _, uri ->
            changeItems { list -> list.map { if (it.id == item.id) it.copy(text = path.substringAfterLast('/'), uri = uri?.toString()) else it } }
            if (!visible) Notices.file(app, item.id, path.substringAfterLast('/'), state.nameOfComputer(transfer), uri)
        }
    }

    /** Something for the clipboard. It is not kept anywhere else. */
    private fun picture(state: FileState) {
        val file = File((state as? FileState.Finished)?.path ?: return)
        val uri = FileProvider.getUriForFile(app, "${app.packageName}.clipboard", file)
        val clip = ClipData.newUri(app.contentResolver, "Airtwine", uri)
        try {
            app.getSystemService(ClipboardManager::class.java).setPrimaryClip(clip)
        } catch (err: RuntimeException) {
            Log.w(TAG, "the picture cannot be copied", err)
            return
        }
        for (old in pictures.listFiles().orEmpty()) if (old != file && old.lastModified() < file.lastModified()) old.delete()
    }

    private fun FileState.nameOfComputer(transfer: Transfer) = current.value.nameOf(transfer.computer)

    private fun item(computer: String, incoming: Boolean, kind: Kind, text: String): Item {
        val now = System.currentTimeMillis()
        return Item("$now-${System.nanoTime()}", computer, now, incoming, kind, text)
    }

    private fun add(item: Item) = changeItems { listOf(item) + it }

    private fun changeItems(change: (List<Item>) -> List<Item>) {
        current.update { it.copy(items = change(it.items)) }
        saving.trySend(Unit)
    }

    /** Writing is allowed from the background, only reading is not. */
    fun copy(text: String) {
        app.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("Airtwine", text))
    }

    // ---- What the link must know about the phone ----

    private fun watchBattery() {
        val receiver = object : BroadcastReceiver() {
            private var hot = false

            override fun onReceive(context: Context, intent: Intent) {
                val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1)
                val full = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100)
                if (level < 0 || full <= 0) return
                val charging = intent.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) != 0
                val percent = (level * 100 / full).toUInt()
                // Tenths of a degree. The gap keeps it from going back and forth.
                hot = intent.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0) >= if (hot) 420 else 450
                val now = hot
                scope.launch { link?.setBattery(percent, charging, now) }
            }
        }
        app.registerReceiver(receiver, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
    }

    private fun watchNetwork() {
        val callback = object : ConnectivityManager.NetworkCallback() {
            private var last: String? = null

            // Signal strength also lands here; only a different network matters.
            override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                val wifi = capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
                report("$network $wifi", online = true)
            }

            override fun onLost(network: Network) = report("none", online = false)

            private var blocked = false

            /** Battery saver keeps apps in the background off the network. The network itself stays the same. */
            override fun onBlockedStatusChanged(network: Network, blocked: Boolean) {
                if (this.blocked && !blocked) scope.launch { link?.networkChanged(true) }
                this.blocked = blocked
            }

            private fun report(now: String, online: Boolean) {
                val first = last == null
                if (now == last) return
                last = now
                // The first report only repeats what the link found out by itself.
                if (first && online) return
                Log.i(TAG, "network: $now")
                if (online) lookAround()
                scope.launch { link?.networkChanged(online) }
            }
        }
        app.getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(callback)
    }

    private val multicast = app.getSystemService(WifiManager::class.java)
        .createMulticastLock("airtwine:search")
        .apply { setReferenceCounted(false) }
    private var looking: Job? = null

    /** Phones ignore answers on the local network unless told otherwise. That costs battery, so not for long. */
    @Synchronized
    private fun lookAround() {
        looking?.cancel()
        multicast.acquire()
        looking = scope.launch {
            delay(LOOK_AROUND)
            multicast.release()
        }
    }
}

fun isAddress(text: String): Boolean {
    if (text.any { it.isWhitespace() }) return false
    val address = Uri.parse(text)
    return address.scheme?.lowercase() in listOf("http", "https") && !address.host.isNullOrEmpty()
}
