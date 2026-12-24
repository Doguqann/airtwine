package io.github.airtwine.ui

import android.annotation.SuppressLint
import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.util.Log
import android.util.Size
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.camera.compose.CameraXViewfinder
import androidx.camera.core.Camera
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageCapture
import androidx.camera.core.ImageCaptureException
import androidx.camera.core.ImageProxy
import androidx.camera.core.Preview
import androidx.camera.core.SurfaceRequest
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.lifecycle.awaitInstance
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LocalLifecycleOwner
import io.github.airtwine.Finish
import io.github.airtwine.Hub
import io.github.airtwine.MAX_PAGES
import io.github.airtwine.Photo
import io.github.airtwine.R
import io.github.airtwine.Scan
import io.github.airtwine.ScanPage
import io.github.airtwine.State
import io.github.airtwine.TAG
import io.github.airtwine.render
import io.github.airtwine.turned
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import uniffi.airtwine_ffi.findPaper
import java.io.IOException
import java.util.concurrent.Executors
import kotlin.coroutines.resume

/** From paper to a PDF on the computer: photo, corners, pages. */
@SuppressLint("SourceLockedOrientationActivity")
@Composable
fun PaperScreen(hub: Hub, state: State, onClose: () -> Unit) {
    val computer = state.computer ?: return
    val scan = remember { hub.scan() }
    val scope = rememberCoroutineScope()
    val activity = LocalActivity.current
    var adding by remember { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    val name = stringResource(R.string.paper_name)

    // The picture of the camera would jump around while the phone is held over a table.
    DisposableEffect(activity) {
        val before = activity?.requestedOrientation
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        onDispose { if (before != null) activity.requestedOrientation = before }
    }

    fun leave() {
        hub.endScan()
        onClose()
    }

    fun back() {
        when {
            busy -> {}
            scan.photo != null -> scan.photo = null
            adding && scan.pages.isNotEmpty() -> adding = false
            scan.pages.isNotEmpty() -> leaving = true
            else -> leave()
        }
    }

    /** One thing at a time, and a phone that is full or out of memory only costs this page. */
    fun work(job: suspend () -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                job()
            } catch (err: IOException) {
                Log.w(TAG, "the page failed", err)
                hub.say(R.string.paper_failed)
            } catch (err: OutOfMemoryError) {
                Log.w(TAG, "the page is too large", err)
                hub.say(R.string.paper_failed)
            } finally {
                busy = false
            }
        }
    }

    BackHandler { back() }
    Page(stringResource(R.string.paper), ::back) {
        val photo = scan.photo
        when {
            photo != null -> Corners(photo, busy, { scan.photo = null }) { corners ->
                work {
                    scan.accept(photo, corners)
                    adding = false
                }
            }
            adding || scan.pages.isEmpty() -> Shoot(hub, scan, busy) { job ->
                work {
                    val before = scan.pages.size
                    job()
                    // A clear sheet is a page already, without another question.
                    if (scan.pages.size > before) adding = false
                }
            }
            else -> Pages(scan, busy, onAdd = { adding = true }, onCorners = { page -> work { scan.reopen(page) } }) {
                work {
                    hub.sendFiles(computer.id, listOf(scan.pdf(name)))
                    hub.say(if (computer.online) R.string.paper_sent else R.string.queued)
                    leave()
                }
            }
        }
    }
    if (leaving) Ask(stringResource(R.string.paper_leave), stringResource(R.string.paper_leave_hint), stringResource(R.string.paper_leave_yes), ::leave) { leaving = false }
}

@Composable
private fun ColumnScope.Shoot(hub: Hub, scan: Scan, busy: Boolean, work: (suspend () -> Unit) -> Unit) {
    val context = LocalContext.current
    val access = rememberCameraAccess()
    val capture = remember {
        ImageCapture.Builder().setResolutionSelector(fourToThree(Size(3264, 2448)))
            .setCaptureMode(ImageCapture.CAPTURE_MODE_MAXIMIZE_QUALITY).build()
    }
    var camera by remember { mutableStateOf<Camera?>(null) }
    var light by remember { mutableStateOf(false) }
    val gallery = rememberLauncherForActivityResult(PickVisualMedia()) { uri ->
        if (uri != null) work { scan.open(context, uri) }
    }
    Box(Modifier.weight(1f).fillMaxWidth().padding(horizontal = 10.dp), Alignment.Center) {
        if (access.allowed) {
            Box(Modifier.aspectRatio(3f / 4f).clip(RoundedCornerShape(Radius.panel)).background(colors.panel)) {
                Finder(capture) { camera = it }
            }
        } else {
            CameraOff(access)
        }
    }
    Label(stringResource(R.string.paper_hint), Type.detail, Modifier.fillMaxWidth().padding(horizontal = 26.dp), color = colors.text2, align = TextAlign.Center)
    Row(Modifier.fillMaxWidth().padding(26.dp, 6.dp, 26.dp, 10.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
        IconButton(R.drawable.ic_image, stringResource(R.string.paper_gallery), filled = true) {
            gallery.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
        }
        val ready = camera != null && !busy
        Box(
            Modifier.size(72.dp).alpha(if (ready) 1f else .4f).clip(CircleShape).background(colors.accent)
                .clickable(ready, role = Role.Button) {
                    work {
                        val picture = capture.take()
                        if (picture == null) hub.say(R.string.paper_failed) else scan.take(picture)
                    }
                },
            Alignment.Center,
        ) { Icon(R.drawable.ic_camera, 30.dp, colors.onAccent, stringResource(R.string.paper_shoot)) }
        if (camera?.cameraInfo?.hasFlashUnit() == true) {
            Box(
                Modifier.size(44.dp).clip(RoundedCornerShape(Radius.button)).background(if (light) colors.accent else colors.raised)
                    .clickable(role = Role.Switch) { light = !light; camera?.cameraControl?.enableTorch(light) },
                Alignment.Center,
            ) { Icon(R.drawable.ic_lightbulb, 20.dp, if (light) colors.onAccent else colors.text, stringResource(R.string.paper_light)) }
        } else {
            Box(Modifier.size(44.dp))
        }
    }
}

/** All pictures of the camera have the same shape, so that a place in one is the same in the others. */
private fun fourToThree(size: Size) = ResolutionSelector.Builder()
    .setAspectRatioStrategy(AspectRatioStrategy.RATIO_4_3_FALLBACK_AUTO_STRATEGY)
    .setResolutionStrategy(ResolutionStrategy(size, ResolutionStrategy.FALLBACK_RULE_CLOSEST_LOWER_THEN_HIGHER))
    .build()

/** The picture of the camera, with a line around the sheet that it sees. */
@Composable
private fun Finder(capture: ImageCapture, onCamera: (Camera?) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    var surface by remember { mutableStateOf<SurfaceRequest?>(null) }
    var sheet by remember { mutableStateOf<List<Offset>>(emptyList()) }
    LaunchedEffect(owner) {
        val provider = ProcessCameraProvider.awaitInstance(context)
        val worker = Executors.newSingleThreadExecutor()
        val preview = Preview.Builder().setResolutionSelector(fourToThree(Size(1440, 1080))).build()
            .apply { setSurfaceProvider { surface = it } }
        val analysis = ImageAnalysis.Builder().setResolutionSelector(fourToThree(Size(640, 480))).build()
        var missed = 0
        analysis.setAnalyzer(worker) { image ->
            val found = image.use(::look)
            context.mainExecutor.execute {
                // One bad picture in between must not make the line flicker.
                missed = if (found.isEmpty()) missed + 1 else 0
                if (found.isNotEmpty() || missed > 4) sheet = found
            }
        }
        try {
            onCamera(provider.bindToLifecycle(owner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis, capture))
            awaitCancellation()
        } catch (err: IllegalArgumentException) {
            Log.w(TAG, "no camera", err)
        } finally {
            onCamera(null)
            provider.unbind(preview, analysis, capture)
            worker.shutdown()
        }
    }
    surface?.let { CameraXViewfinder(it, Modifier.fillMaxSize()) }
    val ink = colors.accent
    Canvas(Modifier.fillMaxSize()) { if (sheet.isNotEmpty()) outline(sheet, ink) }
}

/** The first plane is the picture in shades of grey. */
private fun look(image: ImageProxy): List<Offset> {
    val plane = image.planes[0]
    val bytes = ByteArray(plane.buffer.remaining()).also { plane.buffer.get(it) }
    val found = findPaper(bytes, image.width.toUInt(), image.height.toUInt(), plane.rowStride.toUInt())?.corners ?: return emptyList()
    val upright = found.map {
        when (image.imageInfo.rotationDegrees) {
            90 -> Offset(1 - it.y, it.x)
            180 -> Offset(1 - it.x, 1 - it.y)
            270 -> Offset(it.y, 1 - it.x)
            else -> Offset(it.x, it.y)
        }
    }
    val first = upright.indices.minBy { upright[it].x + upright[it].y }
    return List(4) { upright[(first + it) % 4] }
}

private fun DrawScope.outline(corners: List<Offset>, ink: androidx.compose.ui.graphics.Color) {
    val path = Path()
    corners.forEachIndexed { index, corner ->
        if (index == 0) path.moveTo(corner.x * size.width, corner.y * size.height) else path.lineTo(corner.x * size.width, corner.y * size.height)
    }
    path.close()
    drawPath(path, ink, alpha = .14f)
    drawPath(path, ink, style = Stroke(3.dp.toPx(), join = StrokeJoin.Round))
}

private suspend fun ImageCapture.take(): Bitmap? = suspendCancellableCoroutine { waiting ->
    val worker = Executors.newSingleThreadExecutor()
    takePicture(worker, object : ImageCapture.OnImageCapturedCallback() {
        override fun onCaptureSuccess(image: ImageProxy) {
            val picture = try {
                image.use { it.toBitmap().turned(it.imageInfo.rotationDegrees) }
            } catch (err: OutOfMemoryError) {
                Log.w(TAG, "the photo is too large", err)
                null
            }
            waiting.resume(picture)
            worker.shutdown()
        }

        override fun onError(err: ImageCaptureException) {
            Log.w(TAG, "no photo", err)
            waiting.resume(null)
            worker.shutdown()
        }
    })
}

/** The corners can be moved from anywhere near them, so that the finger does not hide them. */
@Composable
private fun ColumnScope.Corners(photo: Photo, busy: Boolean, onAgain: () -> Unit, onDone: (List<Offset>) -> Unit) {
    var corners by remember(photo) { mutableStateOf(photo.corners) }
    val picture = remember(photo) { photo.picture.asImageBitmap() }
    Box(Modifier.weight(1f).fillMaxWidth().padding(20.dp, 10.dp), Alignment.Center) {
        val ink = colors.accent
        val middle = colors.onAccent
        Box(
            Modifier.aspectRatio(picture.width.toFloat() / picture.height).pointerInput(photo) {
                var held = 0
                detectDragGestures(
                    onDragStart = { at ->
                        held = corners.indices.minBy { (Offset(corners[it].x * size.width, corners[it].y * size.height) - at).getDistance() }
                    },
                ) { change, by ->
                    change.consume()
                    val moved = corners.toMutableList()
                    moved[held] = Offset(
                        (corners[held].x + by.x / size.width).coerceIn(0f, 1f), (corners[held].y + by.y / size.height).coerceIn(0f, 1f),
                    )
                    if (isSheet(moved)) corners = moved
                }
            },
        ) {
            Image(picture, null, Modifier.fillMaxSize())
            Canvas(Modifier.fillMaxSize()) {
                outline(corners, ink)
                for (corner in corners) {
                    val at = Offset(corner.x * size.width, corner.y * size.height)
                    drawCircle(ink, 11.dp.toPx(), at)
                    drawCircle(middle, 4.dp.toPx(), at)
                }
            }
        }
    }
    Label(stringResource(if (photo.page == null) R.string.paper_unsure else R.string.paper_corners), Type.detail, Modifier.fillMaxWidth().padding(horizontal = 26.dp), color = colors.text2, align = TextAlign.Center)
    Row(Modifier.fillMaxWidth().padding(10.dp, 6.dp, 10.dp, 0.dp), Arrangement.spacedBy(8.dp)) {
        Button(stringResource(if (photo.page == null) R.string.paper_again else R.string.cancel), Modifier.weight(1f), enabled = !busy, onClick = onAgain)
        Button(stringResource(R.string.paper_use), Modifier.weight(1f), R.drawable.ic_check, accent = true, enabled = !busy) { onDone(corners) }
    }
}

/** Not folded over, and not squeezed to nothing. */
private fun isSheet(corners: List<Offset>) = corners.indices.all {
    val (a, b, c) = List(3) { step -> corners[(it + step) % 4] }
    (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x) > .004f
}

@Composable
private fun ColumnScope.Pages(scan: Scan, busy: Boolean, onAdd: () -> Unit, onCorners: (ScanPage) -> Unit, onSend: () -> Unit) {
    val pager = rememberPagerState(scan.pages.lastIndex) { scan.pages.size }
    val page = scan.pages.getOrNull(pager.currentPage.coerceAtMost(scan.pages.lastIndex)) ?: return
    fun change(new: ScanPage) {
        val at = scan.pages.indexOf(page)
        if (at >= 0) scan.pages[at] = new
    }
    HorizontalPager(pager, Modifier.weight(1f).fillMaxWidth(), key = { scan.pages[it].file.name }) { index ->
        scan.pages.getOrNull(index)?.let { Paper(it) }
    }
    Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp), Arrangement.spacedBy(6.dp), Alignment.CenterVertically) {
        Label(
            stringResource(R.string.paper_page, pager.currentPage + 1, scan.pages.size), Type.detail,
            Modifier.weight(1f).padding(horizontal = 8.dp), color = colors.text2,
        )
        IconButton(R.drawable.ic_pencil_simple, stringResource(R.string.paper_edit), filled = true) { if (!busy) onCorners(page) }
        IconButton(R.drawable.ic_arrow_clockwise, stringResource(R.string.paper_turn), filled = true) { change(page.copy(turns = (page.turns + 1) % 4)) }
        IconButton(R.drawable.ic_trash, stringResource(R.string.paper_remove), filled = true) { if (!busy) scan.remove(page) }
    }
    val finishes = listOf(Finish.CLEAN to R.string.paper_clean, Finish.INK to R.string.paper_ink, Finish.PLAIN to R.string.paper_plain)
    Pick(finishes.map { (finish, name) -> finish to stringResource(name) }, page.finish, Modifier.padding(horizontal = 10.dp)) { change(page.copy(finish = it)) }
    Row(Modifier.fillMaxWidth().padding(horizontal = 10.dp), Arrangement.spacedBy(8.dp)) {
        Button(stringResource(R.string.paper_add), Modifier.weight(1f), R.drawable.ic_plus, enabled = !busy && scan.pages.size < MAX_PAGES, onClick = onAdd)
        Button(stringResource(if (busy) R.string.paper_busy else R.string.send), Modifier.weight(1f), R.drawable.ic_arrow_up, accent = true, enabled = !busy, onClick = onSend)
    }
}

@Composable
private fun Paper(page: ScanPage) = Box(Modifier.fillMaxSize().padding(20.dp, 6.dp), Alignment.Center) {
    val picture by produceState<Bitmap?>(null, page) {
        value = withContext(Dispatchers.Default) {
            try {
                page.render(2)
            } catch (err: IOException) {
                // Taken away a moment ago.
                Log.i(TAG, "no page to show", err)
                null
            }
        }
    }
    picture?.let {
        Image(it.asImageBitmap(), stringResource(R.string.paper), Modifier.aspectRatio(it.width.toFloat() / it.height).clip(RoundedCornerShape(6.dp)))
    }
}
