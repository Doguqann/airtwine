package io.github.airtwine

import java.util.TreeMap
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt

/** All lengths are in frames: 48 are a millisecond. */
const val RATE = 48_000
const val MS = 48

/** How much comes at once from Windows, in two packets. */
private const val PERIOD = 10 * MS
private const val LEAST = 3 * MS
/** Less than this is not worth a splice. */
private const val SLACK = 6 * MS
private const val OVERLAP = 5 * MS
private const val SEARCH = 5 * MS
private const val SHORTEST = 2 * MS
private const val SOFT = MS
/** What was played stays that long, to go on from it when something is missing. */
private const val PAST = 30 * MS
private const val AGAIN_NS = 10_000_000L

/** The time is the one of the first frame on the clock of the computer, in units of 100 ns. A pause came before the first. */
class Packet(val first: Boolean, val time: Long, val sound: ShortArray)

/**
 * Brings the packets into order and keeps as little as possible waiting.
 *
 * The samples stay as they are. Only when too much or too little waits, a piece is left out or repeated
 * where the sound is most like itself, so that nobody hears the seam.
 */
class Playout(far: Boolean) {
    /** Over the internet the packets come far less evenly, so more may wait, and it learns that faster. */
    private val most = (if (far) 250 else 100) * MS
    private val worth = if (far) 200_000_000L else 50_000_000L
    private val step = (if (far) 30 else 10) * MS
    private val rest = if (far) 1_000_000_000L else 5_000_000_000L

    private var data = ShortArray(2 * RATE * 2)
    private var start = PAST
    private var fill = 0
    /** On the computer's clock, after the last frame. */
    private var end = 0L

    private var next: Int? = null
    private val early = TreeMap<Int, Packet>()
    private val asked = HashMap<Int, Long>()
    private var tail: ShortArray? = null

    private var filling = true
    private var dry = 0L
    private var learned = 0L
    private var soften = false

    /** What has to be left right before the next sound arrives. It learns from every gap. */
    private var safety = (if (far) 30 else 10) * MS
    private var low = Int.MAX_VALUE
    private var sum = 0L
    private var count = 0
    private var played = 0
    private var change = 0
    private var tooMuch = 0
    private var tooLittle = 0
    private val lows = ArrayDeque<Int>()

    var gaps = 0
        private set
    private var longest = 0
    var lost = 0
        private set
    var splices = 0
        private set

    /** Returns the numbers of the packets that are missing. */
    @Synchronized
    fun put(number: Int, packet: Packet, now: Long): List<Int> {
        val expected = next ?: number
        if (number < expected) return emptyList()
        if (number - expected > 400) early.clear()
        next = if (number - expected > 400) number else expected
        early[number] = packet
        follow(now)
        if (change != 0) splice()
        (this as Object).notifyAll()
        if (early.isEmpty()) {
            asked.clear()
            return emptyList()
        }
        return (next!! until early.lastKey()).filter { it !in early && now - (asked[it] ?: 0L) > AGAIN_NS }.take(32)
            .onEach { asked[it] = now }
    }

    private fun follow(now: Long) {
        while (true) {
            val packet = early.remove(next!!) ?: return
            next = next!! + 1
            if (packet.sound.isEmpty()) continue
            var late = false
            if (dry != 0L) {
                // After a pause nothing was late.
                if (!packet.first) {
                    gaps++
                    soften = true
                    late = true
                    longest = max(longest, ((now - dry) / 1_000_000).toInt())
                    // Waiting for the rare long ones all the time would be worse than hearing them.
                    // Several within a short time are one and the same hiccup.
                    if (now - dry < worth && now - learned > rest) {
                        learned = now
                        safety = min(most, safety + ((now - dry) / 1_000_000 * MS).toInt().coerceIn(2 * MS, step))
                    }
                    lows.clear()
                }
                dry = 0
            }
            append(packet.sound)
            end = packet.time + packet.sound.size / 2 * 10_000_000L / RATE
            if (late) {
                // It goes on at once. Repeating a little makes up for what should be waiting.
                filling = false
                forget()
                change = min(safety + PERIOD / 2, 10 * MS)
            }
        }
    }

    private fun append(sound: ShortArray) {
        val frames = sound.size / 2
        if ((start + fill + frames) * 2 > data.size) {
            // Nobody takes it, or it is time to move back to the beginning.
            if (fill + frames + PAST > data.size / 2) {
                start += fill
                fill = 0
            }
            val past = min(PAST, start)
            System.arraycopy(data, (start - past) * 2, data, 0, (past + fill) * 2)
            start = past
        }
        val to = (start + fill) * 2
        System.arraycopy(sound, 0, data, to, sound.size)
        tail?.let { old ->
            val length = min(old.size / 2, frames)
            for (i in 0 until length * 2) data[to + i] = mix(old[i], data[to + i], i / 2, length)
        }
        tail = null
        fill += frames
    }

    private fun mix(from: Short, to: Short, at: Int, length: Int): Short = ((from * (length - at) + to * at) / length).toShort()

    /** Something never came: the sound before it goes on backwards, which begins without a jump. */
    private fun cover(now: Long) {
        val missing = early.firstKey() - next!!
        lost += missing
        val length = min(missing, 2) * PERIOD / 2
        val last = start + fill
        val mirror = ShortArray((length + SOFT) * 2) { i -> data[(last - 1 - i / 2) * 2 + i % 2] }
        append(mirror.copyOf(length * 2))
        tail = mirror.copyOfRange(length * 2, mirror.size)
        next = early.firstKey()
        follow(now)
    }

    /**
     * Fills [out] in any case, if need be after [patience] nanoseconds. Returns when its first frame was
     * played on the computer, or 0 when it is only silence.
     */
    @Synchronized
    fun take(out: ShortArray, patience: Long): Long {
        val frames = out.size / 2
        val until = System.nanoTime() + patience
        while (if (filling) fill < max(frames, safety + PERIOD) else fill < frames) {
            val left = if (filling) 0 else (until - System.nanoTime()) / 1_000
            if (left > 0) {
                (this as Object).wait(left / 1_000, (left % 1_000).toInt() * 1_000)
                continue
            }
            if (!filling && early.isNotEmpty()) {
                cover(System.nanoTime())
                continue
            }
            if (filling) {
                out.fill(0)
                return 0
            }
            // Fades away instead of stopping at once.
            val last = start + fill
            for (i in out.indices) {
                val at = start + i / 2
                out[i] = mix(data[(if (at < last) at else 2 * last - 1 - at) * 2 + i % 2], 0, i / 2, frames)
            }
            start += fill
            fill = 0
            filling = true
            dry = System.nanoTime()
            return 0
        }
        System.arraycopy(data, start * 2, out, 0, out.size)
        if (filling) {
            filling = false
            forget()
        }
        if (soften) for (i in out.indices) out[i] = mix(0, out[i], i / 2, frames)
        soften = false
        val time = end - fill * 10_000_000L / RATE
        start += frames
        fill -= frames
        low = min(low, fill)
        sum += fill
        count++
        played += frames
        if (played >= RATE / 4) consider()
        return time
    }

    private fun forget() {
        low = Int.MAX_VALUE
        sum = 0
        count = 0
        played = 0
        change = 0
    }

    private fun consider() {
        val usual = (sum / count).toInt()
        val least = low
        forget()
        lows.addLast(least)
        if (lows.size >= 40) {
            // For ten seconds some of it was never needed.
            val spare = lows.min() - LEAST
            if (spare > 0) safety = max(LEAST, safety - (spare + 1) / 2)
            lows.clear()
        }
        // Even the least was more than needed. A lot of it goes at once, a little when it stays so.
        tooMuch = if (least > safety + SLACK) tooMuch + 1 else 0
        // The clock of the phone is the faster one.
        tooLittle = if (usual < safety + PERIOD / 2 - SLACK) tooLittle + 1 else 0
        if (tooMuch >= 8 || least > safety + 4 * SLACK) change = safety - least
        else if (tooLittle >= 12) change = min(safety + PERIOD / 2 - usual, 10 * MS)
    }

    /** Leaves out about -[change] frames, or repeats [change]. */
    private fun splice() {
        val from = max(SHORTEST, abs(change) - SEARCH)
        val to = min(abs(change) + SEARCH, fill - OVERLAP)
        // Not enough is there yet for a good seam.
        if (to < from) return
        var best = from
        var most = -2.0
        for (lag in from..to step 4) likeness(lag).let { if (it > most) { most = it; best = lag } }
        for (lag in max(from, best - 3)..min(to, best + 3)) likeness(lag).let { if (it > most) { most = it; best = lag } }
        val first = start * 2
        val second = (start + best) * 2
        if (change < 0) {
            for (i in 0 until OVERLAP * 2) data[second + i] = mix(data[first + i], data[second + i], i / 2, OVERLAP)
            start += best
            fill -= best
        } else {
            if (best > start) return
            System.arraycopy(data, first, data, first - best * 2, best * 2)
            for (i in 0 until OVERLAP * 2) data[first + i] = mix(data[second + i], data[first + i], i / 2, OVERLAP)
            start -= best
            fill += best
        }
        splices++
        tooMuch = 0
        tooLittle = 0
        lows.clear()
        forget()
    }

    private fun likeness(lag: Int): Double {
        var both = 0.0
        var one = 1.0
        var other = 1.0
        for (i in 0 until OVERLAP step 2) {
            val a = (data[(start + i) * 2] + data[(start + i) * 2 + 1]).toDouble()
            val b = (data[(start + lag + i) * 2] + data[(start + lag + i) * 2 + 1]).toDouble()
            both += a * b
            one += a * a
            other += b * b
        }
        return both / sqrt(one * other)
    }

    @Synchronized
    override fun toString() = "waiting ${fill / MS} ms, safety ${safety / MS} ms, $gaps gaps up to $longest ms, $lost lost, $splices splices"
}
