package dev.local.murmur.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.core.content.FileProvider
import dev.local.murmur.LectureExport
import java.io.File

internal fun shareText(context: Context, title: String, text: String) {
    context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).apply {
        type = "text/plain"
        putExtra(Intent.EXTRA_SUBJECT, title)
        putExtra(Intent.EXTRA_TEXT, text)
    }, "Share transcript"))
}

internal fun encodedAudio(context: Context, wav: File, title: String): File {
    val directory = File(context.cacheDir, "exports").apply { mkdirs() }
    val cutoff = System.currentTimeMillis() - java.util.concurrent.TimeUnit.DAYS.toMillis(1)
    directory.listFiles()?.filter { it.lastModified() < cutoff }?.forEach { it.deleteRecursively() }
    val export = java.nio.file.Files.createTempDirectory(directory.toPath(), "audio-").toFile()
    return File(export, LectureExport.fileName(title, "m4a")).also { file ->
        try {
            LectureExport.writeM4a(wav, file)
        } catch (error: Exception) {
            export.deleteRecursively()
            throw error
        }
    }
}

internal fun copyToUri(context: Context, file: File, uri: Uri) {
    val output = context.contentResolver.openOutputStream(uri, "wt") ?: error("Could not open the chosen file.")
    output.use { stream -> file.inputStream().use { it.copyTo(stream) } }
}

internal fun writeToUri(context: Context, uri: Uri, text: String) {
    val output = context.contentResolver.openOutputStream(uri, "wt") ?: error("Could not open the chosen file.")
    output.use { it.write(text.toByteArray(Charsets.UTF_8)) }
}

internal fun shareAudio(context: Context, file: File) {
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.updates", file)
    context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).apply {
        type = "audio/mp4"
        putExtra(Intent.EXTRA_STREAM, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }, "Share lecture audio"))
}
