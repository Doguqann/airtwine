package io.github.airtwine.ui

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import android.util.Log
import android.util.Size
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BinaryBitmap
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader
import io.github.airtwine.Copied
import io.github.airtwine.Notices
import io.github.airtwine.R
import io.github.airtwine.TAG
import io.github.airtwine.app
import io.github.airtwine.readClipboard
import kotlinx.coroutines.awaitCancellation
import java.util.concurrent.Executors

private const val PREFIX = "AIRTWINE:"

/** The very first screen. */
@Composable
fun AddScreen(onScan: () -> Unit) = Column(
    Modifier.fillMaxSize().safeDrawingPadding().verticalScroll(rememberScrollState()).padding(26.dp, 20.dp),
    Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
) {
    Icon(R.drawable.ic_laptop, 56.dp, colors.accentText)
    Label(stringResource(R.string.add_title), Type.title, Modifier.padding(top = 8.dp, bottom = 4.dp))
    listOf(R.string.add_step_1, R.string.add_step_2, R.string.add_step_3).forEachIndexed { index, step ->
        Row(Modifier.asOne(), Arrangement.spacedBy(14.dp)) {
            Label("${index + 1}", Type.heading, Modifier.width(10.dp))
            Label(stringResource(step), Type.body, color = colors.text2)
        }
    }
    Button(stringResource(R.string.scan), Modifier.fillMaxWidth().padding(top = 18.dp), R.drawable.ic_qr_code, accent = true, onClick = onScan)
}

@Composable
fun ScanScreen(onCode: (String) -> Unit, onClose: () -> Unit) {
    val context = LocalContext.current
    val hub = context.app.hub
    val camera = rememberCameraAccess()
    Column(Modifier.fillMaxSize().safeDrawingPadding().padding(10.dp), Arrangement.spacedBy(12.dp)) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
            IconButton(R.drawable.ic_caret_left, stringResource(R.string.back), onClick = onClose)
            Label(stringResource(R.string.scan), Type.device)
        }
        Box(
            Modifier.weight(1f).fillMaxWidth().clip(RoundedCornerShape(Radius.panel)).background(colors.panel), Alignment.Center,
        ) {
            if (camera.allowed) {
                Camera { text -> if (text.startsWith(PREFIX)) onCode(text) else hub.say(R.string.bad_code) }
            } else {
                CameraOff(camera)
            }
        }
        if (camera.allowed) {
            Label(stringResource(R.string.scan_hint), Type.body, Modifier.fillMaxWidth(), color = colors.text2, align = TextAlign.Center)
        }
        Button(stringResource(R.string.paste_code), Modifier.fillMaxWidth(), R.drawable.ic_clipboard_text) {
            val copied = context.readClipboard()
            if (copied is Copied.Text) onCode(copied.text.trim()) else hub.say(R.string.clipboard_empty)
        }
    }
}

class CameraAccess(val allowed: Boolean, val ask: () -> Unit)

/** Asks for the camera once by itself, and notices when that changes in the settings of Android. */
@Composable
fun rememberCameraAccess(): CameraAccess {
    val context = LocalContext.current
    fun allowed() = context.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
    var camera by remember { mutableStateOf(allowed()) }
    val ask = rememberLauncherForActivityResult(RequestPermission()) { camera = it }
    LaunchedEffect(Unit) { if (!camera) ask.launch(Manifest.permission.CAMERA) }
    LifecycleResumeEffect(Unit) {
        camera = allowed()
        onPauseOrDispose {}
    }
    return CameraAccess(camera) { ask.launch(Manifest.permission.CAMERA) }
}

@Composable
fun CameraOff(camera: CameraAccess) {
    val context = LocalContext.current
    val activity = LocalActivity.current
    Column(Modifier.padding(26.dp), Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
        Icon(R.drawable.ic_camera_slash, 40.dp, colors.text2)
        Label(stringResource(R.string.camera_title), Type.row, Modifier.padding(top = 6.dp))
        Label(stringResource(R.string.camera_hint), Type.detail, color = colors.text2, align = TextAlign.Center)
        Button(stringResource(R.string.camera_allow), Modifier.padding(top = 10.dp), accent = true) {
            // After two refusals Android does not ask any more, and only its settings are left.
            if (activity?.shouldShowRequestPermissionRationale(Manifest.permission.CAMERA) == true) {
                camera.ask()
            } else {
                Notices.open(
                    context,
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)),
                )
            }
        }
    }
}

@Composable
fun CompareScreen(code: String, onCancel: () -> Unit) = Column(
    Modifier.fillMaxSize().safeDrawingPadding().verticalScroll(rememberScrollState()).padding(26.dp),
    Arrangement.spacedBy(10.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
) {
    Icon(R.drawable.ic_laptop, 48.dp, colors.accentText)
    Label(stringResource(R.string.compare_title), Type.device, Modifier.padding(top = 8.dp), align = TextAlign.Center)
    Label("${code.take(3)} ${code.drop(3)}", Type.digits, lines = 1)
    Label(stringResource(R.string.compare_hint), Type.body, color = colors.text2, align = TextAlign.Center)
    Button(stringResource(R.string.cancel), Modifier.padding(top = 20.dp).widthIn(min = 150.dp), onClick = onCancel)
}

@Composable
fun RingScreen(computer: String, onFound: () -> Unit) = Column(
    Modifier.fillMaxSize().background(colors.window).safeDrawingPadding().padding(26.dp),
    Arrangement.spacedBy(14.dp, Alignment.CenterVertically), Alignment.CenterHorizontally,
) {
    Box(Modifier.size(96.dp).clip(RoundedCornerShape(30.dp)).background(colors.accent), Alignment.Center) {
        Icon(R.drawable.ic_bell_ringing_fill, 48.dp, colors.onAccent)
    }
    Label(stringResource(R.string.ringing, computer), Type.device, Modifier.padding(vertical = 10.dp), align = TextAlign.Center)
    Button(stringResource(R.string.found), Modifier.fillMaxWidth(), R.drawable.ic_check, accent = true, onClick = onFound)
}

/** Shows the picture of the back camera and calls `onText` for a QR code in it, once for the same one. */
@Composable
private fun Camera(onText: (String) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val report by rememberUpdatedState(onText)
    var surface by remember { mutableStateOf<SurfaceRequest?>(null) }
    LaunchedEffect(owner) {
        val provider = ProcessCameraProvider.awaitInstance(context)
        val worker = Executors.newSingleThreadExecutor()
        // A code this dense needs more than the usual 640 x 480.
        val sharp = ResolutionSelector.Builder()
            .setResolutionStrategy(ResolutionStrategy(Size(1280, 720), ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER))
            .build()
        val preview = Preview.Builder().build().apply { setSurfaceProvider { surface = it } }
        val analysis = ImageAnalysis.Builder().setResolutionSelector(sharp).build()
        val reader = CodeReader()
        analysis.setAnalyzer(worker) { image ->
            val text = image.use(reader::read)
            if (text != null) context.mainExecutor.execute { report(text) }
        }
        try {
            provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
            awaitCancellation()
        } catch (err: IllegalArgumentException) {
            Log.w(TAG, "no camera", err)
        } finally {
            provider.unbind(preview, analysis)
            worker.shutdown()
        }
    }
    surface?.let { CameraXViewfinder(it, Modifier.fillMaxSize()) }
}

private class CodeReader {
    private val reader = QRCodeReader()
    private var last: String? = null

    /** The first plane is the picture in shades of grey, and a QR code needs nothing else. */
    fun read(image: ImageProxy): String? {
        val plane = image.planes[0]
        val bytes = ByteArray(plane.buffer.remaining()).also { plane.buffer.get(it) }
        // The last line may be shorter than the others.
        val height = minOf(image.height, (bytes.size + plane.rowStride - image.width) / plane.rowStride)
        val source = PlanarYUVLuminanceSource(bytes, plane.rowStride, height, 0, 0, image.width, height, false)
        val text = try {
            reader.decode(BinaryBitmap(HybridBinarizer(source))).text
        } catch (_: ReaderException) {
            return null
        } finally {
            reader.reset()
        }
        if (text == last) return null
        last = text
        return text
    }
}
