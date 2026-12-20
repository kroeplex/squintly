package io.github.kroeplex.squintly

import android.util.Log
import android.util.Size
import androidx.annotation.OptIn
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.view.CameraController
import androidx.camera.view.LifecycleCameraController
import androidx.camera.view.PreviewView
import androidx.camera.view.TransformExperimental
import androidx.camera.view.transform.CoordinateTransform
import androidx.camera.view.transform.ImageProxyTransformFactory
import androidx.camera.view.transform.OutputTransform
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import java.time.Instant
import java.util.concurrent.Executors
import uniffi.squintly_ffi.FieldScan
import uniffi.squintly_ffi.Frame
import uniffi.squintly_ffi.FrameScan
import uniffi.squintly_ffi.Scanner
import uniffi.squintly_ffi.Spot

private const val TAG = "squintly"

/** Every how many frames a scan is logged, at debug level. */
private const val LOG_EVERY = 30

private val READ = Color(0xFF3DDC84)
private val UNREADABLE = Color(0xFFFFA000)
private val BLANK = Color(0x99FFFFFF)

/** The camera analysis resolution: enough for the digits, small enough to keep up. */
private val ANALYSIS_SIZE = Size(1280, 960)

/** The frame's brightness plane, which is all the scanner reads. */
private fun ImageProxy.toFrame(): Frame {
    val plane = planes[0]
    val buffer = plane.buffer.duplicate().apply { rewind() }
    val luma = ByteArray(buffer.remaining()).also { buffer.get(it) }
    return Frame(
        width = width.toUInt(),
        height = height.toUInt(),
        rowStride = plane.rowStride.toUInt(),
        rotation = imageInfo.rotationDegrees.toUInt(),
        luma = luma,
    )
}

/** A frame's scan, and the map from the upright frame's pixels to the camera output. */
@OptIn(TransformExperimental::class)
private class Scanned(val frame: FrameScan, val fromFrame: OutputTransform)

/**
 * Outlines what the scan found over the preview, mapped with CameraX's own
 * transforms so rotation, crop and aspect ratio all line up.
 */
@OptIn(TransformExperimental::class)
@Composable
private fun Overlay(scanned: Scanned, preview: PreviewView, modifier: Modifier = Modifier) {
    val measurer = rememberTextMeasurer()
    Canvas(modifier) {
        val toView = preview.outputTransform ?: return@Canvas
        val transform = CoordinateTransform(scanned.fromFrame, toView)
        fun at(p: Spot): Offset {
            val point = floatArrayOf(p.x.toFloat(), p.y.toFloat())
            transform.mapPoints(point)
            return Offset(point[0], point[1])
        }
        fun DrawScope.outline(points: List<Spot>, color: Color, width: Float) {
            if (points.size < 3) return
            val path = Path().apply {
                val first = at(points[0])
                moveTo(first.x, first.y)
                points.drop(1).map(::at).forEach { lineTo(it.x, it.y) }
                close()
            }
            drawPath(path, color, style = Stroke(width))
        }
        val scan = scanned.frame.scan
        outline(scan.display, Color.White, 3.dp.toPx())
        for (field in scan.fields) {
            val color = when {
                field.value != null -> READ
                field.unreadable -> UNREADABLE
                else -> BLANK
            }
            outline(field.outline, color, 2.dp.toPx())
            val value = field.value
            if (value != null && field.outline.size == 4) {
                drawText(
                    measurer,
                    value.toString(),
                    topLeft = at(field.outline[1]) + Offset(6.dp.toPx(), 0f),
                    style = TextStyle(color = READ, fontSize = 22.sp, fontWeight = FontWeight.Bold),
                )
            }
        }
        for (indicator in scan.indicators.filter { it.shown }) {
            outline(indicator.outline, READ, 2.dp.toPx())
        }
    }
}

/** How far the current frame has got, in a line. */
private fun status(frame: FrameScan?): String {
    fun count(fields: List<FieldScan>) = "${fields.count { it.value != null }}/${fields.size}"
    val scan = frame?.scan
    return when {
        frame == null || scan == null || scan.display.isEmpty() ->
            "Point the camera at the monitor's display."
        frame.captured -> "Saved. Show the next reading to take another."
        frame.ready -> "Ready: hold still and capture."
        scan.fields.any { it.unreadable } -> "Part of the display can't be read; tilt away from any glare."
        scan.complete -> "Checking: ${frame.agreeing} of ${frame.needed} frames agree."
        else -> {
            val (required, optional) = scan.fields.partition { it.required }
            "Required ${count(required)} · optional ${count(optional)}"
        }
    }
}

/** The live camera, with what it reads outlined, and the controls to keep a reading. */
@OptIn(TransformExperimental::class)
@Composable
fun ScanScreen(
    scanner: Scanner,
    message: String?,
    onMessage: (String) -> Unit,
    onReadPhoto: () -> Unit,
) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val analysis = remember { Executors.newSingleThreadExecutor() }
    val preview = remember { PreviewView(context) }
    var scanned by remember { mutableStateOf<Scanned?>(null) }

    // Set from a tap on Capture until the next frame arrives, so a second tap
    // can't land on a frame that predates the first.
    var capturing by remember { mutableStateOf(false) }
    val controller = remember {
        LifecycleCameraController(context).apply {
            setEnabledUseCases(CameraController.IMAGE_ANALYSIS)
            previewResolutionSelector = ResolutionSelector.Builder()
                .setAspectRatioStrategy(AspectRatioStrategy.RATIO_4_3_FALLBACK_AUTO_STRATEGY)
                .build()
            imageAnalysisResolutionSelector = ResolutionSelector.Builder()
                .setAspectRatioStrategy(AspectRatioStrategy.RATIO_4_3_FALLBACK_AUTO_STRATEGY)
                .setResolutionStrategy(
                    ResolutionStrategy(
                        ANALYSIS_SIZE,
                        ResolutionStrategy.FALLBACK_RULE_CLOSEST_HIGHER_THEN_LOWER,
                    ),
                )
                .build()
            imageAnalysisBackpressureStrategy = ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST
            val main = ContextCompat.getMainExecutor(context)
            val transforms = ImageProxyTransformFactory().apply { isUsingRotationDegrees = true }
            var frames = 0
            setImageAnalysisAnalyzer(analysis) { image ->
                val fromFrame = transforms.getOutputTransform(image)
                val result = image.use { runCatching { scanner.scanFrame(it.toFrame()) } }
                result.onFailure { Log.w(TAG, "Frame scan failed", it) }
                result.onSuccess { frame ->
                    frames += 1
                    if (frames % LOG_EVERY == 1) {
                        val scan = frame.scan
                        Log.d(
                            TAG,
                            "Scanned a ${scan.width}×${scan.height} frame: display " +
                                "${if (scan.display.isEmpty()) "not found" else "found"}, " +
                                "complete ${scan.complete}, agreeing ${frame.agreeing}/${frame.needed}",
                        )
                    }
                    main.execute {
                        scanned = Scanned(frame, fromFrame)
                        capturing = false
                    }
                }
            }
        }
    }
    DisposableEffect(lifecycleOwner) {
        preview.controller = controller
        controller.bindToLifecycle(lifecycleOwner)
        onDispose {
            controller.unbind()
            analysis.shutdown()
        }
    }

    Box(Modifier.fillMaxSize()) {
        AndroidView(factory = { preview }, modifier = Modifier.fillMaxSize())
        scanned?.let { Overlay(it, preview, Modifier.fillMaxSize()) }
        Surface(
            color = MaterialTheme.colorScheme.surface.copy(alpha = 0.85f),
            modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth(),
        ) {
            Column(
                modifier = Modifier.navigationBarsPadding().padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(status(scanned?.frame), style = MaterialTheme.typography.titleMedium)
                message?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    OutlinedButton(onClick = onReadPhoto) { Text("Read a photo") }
                    Button(
                        enabled = scanned?.frame?.ready == true && !capturing,
                        onClick = {
                            capturing = true
                            val record = scanner.capture(Instant.now(), Readings.offsetSeconds())
                            val order = scanned?.frame?.scan?.fields?.map { it.key }.orEmpty()
                            onMessage(
                                when {
                                    record == null -> "Hold still a moment longer."
                                    !Readings.append(context, record) ->
                                        "Couldn't save: the app's storage isn't available."
                                    else -> "Saved: ${summary(record, order)}."
                                },
                            )
                        },
                    ) {
                        Text("Capture")
                    }
                }
            }
        }
    }
}
