package io.github.kroeplex.squintly

import android.content.Context
import android.net.Uri
import android.util.Size
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.ImageProxy
import androidx.camera.core.resolutionselector.AspectRatioStrategy
import androidx.camera.core.resolutionselector.ResolutionSelector
import androidx.camera.core.resolutionselector.ResolutionStrategy
import androidx.camera.view.CameraController
import androidx.camera.view.LifecycleCameraController
import androidx.camera.view.PreviewView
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
import androidx.compose.runtime.rememberCoroutineScope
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
import java.util.concurrent.Executors
import kotlin.math.max
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import uniffi.squintly_ffi.FieldScan
import uniffi.squintly_ffi.Frame
import uniffi.squintly_ffi.Scan
import uniffi.squintly_ffi.Scanner
import uniffi.squintly_ffi.Spot

private val READ = Color(0xFF3DDC84)
private val UNREADABLE = Color(0xFFFFA000)
private val UNREAD = Color(0x99FFFFFF)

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

/** A field's key as people read it: `irregular_heartbeats` as "Irregular heartbeats". */
private fun label(key: String): String = key.replace('_', ' ').replaceFirstChar { it.uppercase() }

/** A summary of a stored record's values, such as "Systolic 128, diastolic 83, pulse 76". */
private fun summary(record: String): String {
    val values = JSONObject(record).getJSONObject("values")
    return values.keys().asSequence()
        .sortedBy { listOf("systolic", "diastolic", "pulse").indexOf(it).let { i -> if (i < 0) 99 else i } }
        .joinToString(", ") { "${label(it).lowercase()} ${values.getInt(it)}" }
        .replaceFirstChar { it.uppercase() }
}

private fun readPhoto(context: Context, scanner: Scanner, uri: Uri): String {
    val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
        ?: return "Couldn't open that photo."
    val photo = runCatching { scanner.readPhoto(bytes, Readings.now()) }.getOrElse {
        return "Couldn't read that photo: ${it.message}"
    }
    val record = photo.record
    return if (record == null) {
        if (photo.scan.display.isEmpty()) {
            "No display found in that photo."
        } else {
            "Couldn't read every value in that photo."
        }
    } else {
        Readings.append(context, record)
        "Saved from the photo: ${summary(record)}."
    }
}

/** Outlines what the scan found, mapped from the frame onto the preview. */
@Composable
private fun Overlay(scan: Scan, modifier: Modifier = Modifier) {
    val measurer = rememberTextMeasurer()
    Canvas(modifier) {
        // The preview fills the view and crops the rest, as the frame does.
        val w = scan.width.toFloat()
        val h = scan.height.toFloat()
        val scale = max(size.width / w, size.height / h)
        val origin = Offset((size.width - w * scale) / 2, (size.height - h * scale) / 2)
        fun at(p: Spot) = origin + Offset(p.x.toFloat() * scale, p.y.toFloat() * scale)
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
        outline(scan.display, Color.White, 3.dp.toPx())
        for (field in scan.fields) {
            val color = when {
                field.value != null -> READ
                field.unreadable -> UNREADABLE
                else -> UNREAD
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

/** How far the current scan has got, in a line. */
private fun status(scan: Scan?): String {
    fun count(fields: List<FieldScan>) = "${fields.count { it.value != null }}/${fields.size}"
    return when {
        scan == null || scan.display.isEmpty() -> "Point the camera at the monitor's display."
        scan.agreeing >= scan.needed -> "Ready: hold still and capture."
        scan.complete -> "Checking: ${scan.agreeing} of ${scan.needed} frames agree."
        else -> {
            val (required, optional) = scan.fields.partition { it.required }
            "Required ${count(required)} · optional ${count(optional)}"
        }
    }
}

/** The live camera, with what it reads outlined, and the controls to keep a reading. */
@Composable
fun ScanScreen() {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val scope = rememberCoroutineScope()
    val scanner = remember { Scanner() }
    val analysis = remember { Executors.newSingleThreadExecutor() }
    var scan by remember { mutableStateOf<Scan?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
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
            setImageAnalysisAnalyzer(analysis) { image ->
                val result = image.use { runCatching { scanner.scanFrame(it.toFrame()) } }
                result.onSuccess { main.execute { scan = it } }
            }
        }
    }
    DisposableEffect(lifecycleOwner) {
        controller.bindToLifecycle(lifecycleOwner)
        onDispose {
            controller.unbind()
            analysis.shutdown()
            scanner.close()
        }
    }
    val pickPhoto = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) {
            scope.launch {
                message = withContext(Dispatchers.IO) { readPhoto(context, scanner, uri) }
            }
        }
    }

    Box(Modifier.fillMaxSize()) {
        AndroidView(
            factory = { PreviewView(it).apply { this.controller = controller } },
            modifier = Modifier.fillMaxSize(),
        )
        scan?.let { Overlay(it, Modifier.fillMaxSize()) }
        Surface(
            color = MaterialTheme.colorScheme.surface.copy(alpha = 0.85f),
            modifier = Modifier.align(Alignment.BottomCenter).fillMaxWidth(),
        ) {
            Column(
                modifier = Modifier.navigationBarsPadding().padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(status(scan), style = MaterialTheme.typography.titleMedium)
                message?.let { Text(it, style = MaterialTheme.typography.bodyMedium) }
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    OutlinedButton(onClick = {
                        pickPhoto.launch(
                            PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly),
                        )
                    }) {
                        Text("Read a photo")
                    }
                    Button(
                        enabled = scan?.let { it.agreeing >= it.needed } == true,
                        onClick = {
                            val record = scanner.capture(Readings.now())
                            message = if (record == null) {
                                "The frames stopped agreeing; hold still a moment."
                            } else {
                                Readings.append(context, record)
                                "Saved: ${summary(record)}."
                            }
                        },
                    ) {
                        Text("Capture")
                    }
                }
            }
        }
    }
}
