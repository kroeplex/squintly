package io.github.kroeplex.squintly

import android.content.Context
import java.io.File
import java.time.Instant
import java.time.ZoneId
import uniffi.squintly_ffi.Record
import uniffi.squintly_ffi.recordToLine

/**
 * The readings taken so far: one record per line, in the app's external files
 * directory, where `adb pull` reaches it.
 */
object Readings {
    /** The readings file, or `null` while the app's external storage is unavailable. */
    fun file(context: Context): File? =
        context.getExternalFilesDir(null)?.let { File(it, "readings.jsonl") }

    /** Appends `record`, or returns false if there is nowhere to store it. */
    fun append(context: Context, record: Record): Boolean {
        val file = file(context) ?: return false
        file.appendText(recordToLine(record) + "\n")
        return true
    }

    /** The device's UTC offset now, in seconds. */
    fun offsetSeconds(): Int = ZoneId.systemDefault().rules.getOffset(Instant.now()).totalSeconds
}

/** A field's key as people read it: `irregular_heartbeats` as "irregular heartbeats". */
fun label(key: String): String = key.replace('_', ' ')

/**
 * A summary of `record`'s values in the device's own field order, such as
 * "Systolic 128, diastolic 83, pulse 76".
 */
fun summary(record: Record, order: List<String>): String {
    val read = record.values.entries
        .sortedBy { (key, _) -> order.indexOf(key).takeIf { it >= 0 } ?: Int.MAX_VALUE }
        .joinToString(", ") { (key, value) -> "${label(key)} $value" }
    val unreadable = record.unreadable.takeIf { it.isNotEmpty() }
        ?.joinToString(prefix = "; couldn't read ") { label(it) }
        .orEmpty()
    return (read + unreadable).replaceFirstChar { it.uppercase() }
}
