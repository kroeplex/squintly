package io.github.kroeplex.squintly

import android.content.Context
import java.io.File
import java.time.OffsetDateTime
import java.time.temporal.ChronoUnit

/**
 * The readings taken so far: one JSON record per line, in the app's external
 * files directory, where `adb pull` can reach it.
 */
object Readings {
    fun file(context: Context): File =
        File(context.getExternalFilesDir(null) ?: context.filesDir, "readings.jsonl")

    fun append(context: Context, record: String) {
        file(context).appendText(record + "\n")
    }

    /** The current time, as ISO 8601 with the UTC offset, to the second. */
    fun now(): String = OffsetDateTime.now().truncatedTo(ChronoUnit.SECONDS).toString()
}
