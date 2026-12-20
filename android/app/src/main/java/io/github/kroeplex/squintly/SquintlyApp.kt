package io.github.kroeplex.squintly

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Button
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LifecycleResumeEffect
import java.time.Instant
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.squintly_ffi.Scanner

/** Reads the photo at `uri` on its own, stores its reading if complete, and says what happened. */
private fun readPhoto(context: Context, scanner: Scanner, uri: Uri): String {
    val bytes = context.contentResolver.openInputStream(uri)?.use { it.readBytes() }
        ?: return "Couldn't open that photo."
    val photo = runCatching { scanner.readPhoto(bytes, Instant.now(), Readings.offsetSeconds()) }
        .getOrElse { return "Couldn't read that photo: ${it.message}" }
    val record = photo.record
    return when {
        record == null && photo.scan.display.isEmpty() -> "No display found in that photo."
        record == null -> "Couldn't read every required value in that photo."
        !Readings.append(context, record) -> "Couldn't save: the app's storage isn't available."
        else -> "Saved from the photo: ${summary(record, photo.scan.fields.map { it.key })}."
    }
}

private fun cameraGranted(context: Context) =
    ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
        PackageManager.PERMISSION_GRANTED

/** The camera scanner once the camera may be used, and a way to read photos either way. */
@Composable
fun SquintlyApp() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val scanner = remember { Scanner() }
    DisposableEffect(Unit) { onDispose { scanner.close() } }
    var message by remember { mutableStateOf<String?>(null) }
    var granted by remember { mutableStateOf(cameraGranted(context)) }
    var refused by remember { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        granted = cameraGranted(context)
        onPauseOrDispose {}
    }
    val request = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        granted = it

        // Once Android stops showing the dialog, only the app's settings can grant it.
        refused = !it && !ActivityCompat.shouldShowRequestPermissionRationale(
            context as Activity,
            Manifest.permission.CAMERA,
        )
    }
    LaunchedEffect(Unit) {
        if (!granted) request.launch(Manifest.permission.CAMERA)
    }
    val pickPhoto = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) {
            scope.launch { message = withContext(Dispatchers.IO) { readPhoto(context, scanner, uri) } }
        }
    }
    val onReadPhoto = {
        pickPhoto.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
    }
    if (granted) {
        ScanScreen(scanner, message, onMessage = { message = it }, onReadPhoto = onReadPhoto)
    } else {
        Column(
            modifier = Modifier.fillMaxSize().padding(32.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text("squintly reads the display through the camera, or from a photo.")
            message?.let { Text(it) }
            if (refused) {
                Button(onClick = {
                    context.startActivity(
                        Intent(
                            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                            Uri.fromParts("package", context.packageName, null),
                        ),
                    )
                }) {
                    Text("Allow the camera in settings")
                }
            } else {
                Button(onClick = { request.launch(Manifest.permission.CAMERA) }) {
                    Text("Allow the camera")
                }
            }
            OutlinedButton(onClick = onReadPhoto) { Text("Read a photo") }
        }
    }
}
