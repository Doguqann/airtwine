package io.github.airtwine

import uniffi.airtwine_ffi.Computer
import uniffi.airtwine_ffi.Ending
import uniffi.airtwine_ffi.Health
import uniffi.airtwine_ffi.Page
import uniffi.airtwine_ffi.ShelfEntry

enum class Kind { FILE, LINK, TEXT }

enum class Progress {
    WAITING, NEEDS_CONSENT, RUNNING, DONE, CANCELLED, NOT_SAVED, CORRUPT, UNREADABLE, LOST, REFUSED;

    val active get() = this == WAITING || this == NEEDS_CONSENT || this == RUNNING
}

/** Something that went to a computer or came from one. */
data class Item(
    val id: String,
    val computer: String,
    val time: Long,
    val incoming: Boolean,
    val kind: Kind,
    /** The name of a file, the address of a link or the text itself. */
    val text: String,
    val size: Long = 0,
    val done: Long = 0,
    val progress: Progress = Progress.DONE,
    /** Where a received file can be opened. */
    val uri: String? = null,
)

enum class Look { DARK, LIGHT, SYSTEM }

data class Settings(
    val name: String,
    val look: Look = Look.DARK,
    val computer: String? = null,
    /** Whether the computers get the notifications, if Android lets us read them. */
    val notices: Boolean = true,
    /** Whether the computers see and control the music of this phone. */
    val music: Boolean = true,
    /** Whether the music on the computers stops when this phone rings. */
    val calls: Boolean = true,
    /** Whether the computer may look at the pictures. */
    val photos: Boolean = false,
    /** Whether the computer may look at the files and download them. */
    val files: Boolean = false,
    /** Whether it may also delete and rename them. */
    val changeFiles: Boolean = false,
    /** Whether the computer may read and write text messages. */
    val texts: Boolean = false,
    /** Whether what plays on a computer shows on the lock screen. */
    val computerMusic: Boolean = true,
    /** Whether the sound of the computer comes with a tenth of the data. */
    val smallSound: Boolean = false,
    val batteryAlerts: Boolean = true,
    /** Asks for the finger before it shows the folders of the computer. */
    val lockFolders: Boolean = true,
    /** Also when it is time to unplug the computer. */
    val batteryHigh: Boolean = false,
    val pointerSpeed: Float = 1.4f,
    /** How long a presentation may take, 0 for no limit. */
    val talkMinutes: Int = 0,
)

/** The buttons of a computer, and the page that fits the program in front there. */
data class Board(val pages: List<Page>, val front: String = "")

data class Slides(val computer: String, val on: Boolean, val number: Int, val count: Int, val notes: String)

/** A command that a button started. */
data class Run(val id: ULong, val computer: String, val label: String, val text: String = "", val ending: Ending? = null)

data class State(
    val settings: Settings,
    /** False until the link works for the first time. */
    val ready: Boolean = false,
    val computers: List<Computer> = emptyList(),
    val items: List<Item> = emptyList(),
    /** What the devices have in common. */
    val shelf: List<ShelfEntry> = emptyList(),
    /** The six digits, while the computer has not answered yet. */
    val pairing: String? = null,
    /** The computer that is looking for this phone. */
    val ringing: String? = null,
    /** What plays on the computers. */
    val shown: List<Shown> = emptyList(),
    val boards: Map<String, Board> = emptyMap(),
    val slides: Slides? = null,
    /** Of the computer that somebody looks at. */
    val health: Pair<String, Health>? = null,
    /** The computer that rings, because the phone looks for it. */
    val seeking: String? = null,
    /** The computer that this phone plays the sound of. */
    val hearing: String? = null,
    /** The end of the time without interruptions, or 0. */
    val focusUntil: Long = 0,
    /** The one on the screen. */
    val run: Run? = null,
) {
    /** The one that is shown and that gets what is sent. */
    val computer = computers.find { it.id == settings.computer } ?: computers.firstOrNull()

    fun nameOf(id: String) = computers.find { it.id == id }?.name.orEmpty()
}
