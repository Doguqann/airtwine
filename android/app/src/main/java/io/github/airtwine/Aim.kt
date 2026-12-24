package io.github.airtwine

import android.content.Context
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.asin
import kotlin.math.atan2

/** Pixels for a turn of one radian: about 30 degrees go across a screen. */
private const val REACH = 3600f

/** Turns the way the phone points into moves of a pointer. The compass is not used, it jumps near metal. */
class Aim(context: Context, private val onMove: (Float, Float) -> Unit) : SensorEventListener {
    private val sensors = context.getSystemService(SensorManager::class.java)
    private val sensor: Sensor? = sensors.getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR)
    private val matrix = FloatArray(9)
    private val yaw = Smooth()
    private val pitch = Smooth()
    private var last: Pair<Float, Float>? = null
    private var turned = 0f
    private var lastYaw = 0f

    fun start() {
        last = null
        turned = 0f
        yaw.reset()
        pitch.reset()
        sensors.registerListener(this, sensor, SensorManager.SENSOR_DELAY_GAME)
    }

    fun stop() = sensors.unregisterListener(this)

    override fun onSensorChanged(event: SensorEvent) {
        SensorManager.getRotationMatrixFromVector(matrix, event.values)
        // Where the upper edge of the phone points, in the room.
        val across = atan2(matrix[1], matrix[4])
        val up = asin(matrix[7].coerceIn(-1f, 1f))
        if (last != null) {
            var step = across - lastYaw
            if (step > PI) step -= 2 * PI.toFloat()
            if (step < -PI) step += 2 * PI.toFloat()
            turned += step
        }
        lastYaw = across
        val seconds = event.timestamp / 1e9
        val now = yaw.next(turned, seconds) to pitch.next(up, seconds)
        last?.let { (x, y) -> onMove((now.first - x) * REACH, (y - now.second) * REACH) }
        last = now
    }

    override fun onAccuracyChanged(sensor: Sensor?, accuracy: Int) {}

    companion object {
        fun works(context: Context) =
            context.getSystemService(SensorManager::class.java).getDefaultSensor(Sensor.TYPE_GAME_ROTATION_VECTOR) != null
    }
}

/** The "1 € filter" of Casiez, Roussel and Vogel: calm when the hand is, and without delay when it moves. */
class Smooth(private val calm: Float = 1.2f, private val quick: Float = 6f) {
    private var value: Float? = null
    private var speed = 0f
    private var at = 0.0

    fun reset() {
        value = null
        speed = 0f
    }

    fun next(raw: Float, seconds: Double): Float {
        val old = value
        val step = (seconds - at).toFloat()
        at = seconds
        if (old == null || step <= 0f) return raw.also { if (old == null) value = it }
        speed += part(1f, step) * ((raw - old) / step - speed)
        return (old + part(calm + quick * abs(speed), step) * (raw - old)).also { value = it }
    }

    private fun part(cutoff: Float, step: Float): Float {
        val r = 2 * PI.toFloat() * cutoff * step
        return r / (r + 1)
    }
}
