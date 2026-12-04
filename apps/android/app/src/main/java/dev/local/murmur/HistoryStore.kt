package dev.local.murmur

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import android.util.JsonWriter
import android.util.JsonReader
import java.io.File
import java.text.BreakIterator
import java.util.Calendar
import java.util.TimeZone
import kotlin.math.roundToInt

internal data class DictationRecord(
    val id: Long,
    val timestamp: Long,
    val raw: String,
    val finalText: String,
    val durationMs: Long,
)

internal data class LectureRecord(
    val id: Long,
    val timestamp: Long,
    val title: String,
    val fileName: String,
    val raw: String,
    val finalText: String,
    val durationMs: Long,
    val status: String,
)

internal data class DictationStats(
    val totalWords: Int,
    val thisWeekWords: Int,
    val previousWeekWords: Int,
    val dictations: Int,
    val recordedMinutes: Double,
    val recordedWpm: Int?,
    val recordingsWithDuration: Int,
    val weekOverWeekPercent: Double?,
    val weeks: List<WeekStats>,
)

internal data class WeekStats(
    val weekStart: Long,
    val words: Int,
    val recordedWpm: Int?,
)

internal class HistoryStore(private val context: Context) : SQLiteOpenHelper(context, "history.db", null, 3) {
    private val settings by lazy { AppSettings(context) }

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL("""
            CREATE TABLE dictations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp INTEGER NOT NULL,
                raw_text TEXT NOT NULL,
                final_text TEXT NOT NULL,
                duration_ms INTEGER NOT NULL,
                legacy_id INTEGER
            )
        """.trimIndent())
        db.execSQL("CREATE INDEX dictations_timestamp ON dictations(timestamp DESC)")
        db.execSQL("CREATE UNIQUE INDEX dictations_legacy_id ON dictations(legacy_id)")
        createLecturesTable(db)
    }

    override fun onUpgrade(db: SQLiteDatabase, oldVersion: Int, newVersion: Int) {
        if (oldVersion < 2) {
            db.execSQL("ALTER TABLE dictations ADD COLUMN legacy_id INTEGER")
            db.execSQL("CREATE UNIQUE INDEX dictations_legacy_id ON dictations(legacy_id)")
        }
        if (oldVersion < 3) createLecturesTable(db)
    }

    private fun createLecturesTable(db: SQLiteDatabase) {
        db.execSQL("""
            CREATE TABLE lectures (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp INTEGER NOT NULL,
                title TEXT NOT NULL,
                file_name TEXT NOT NULL UNIQUE,
                raw_text TEXT NOT NULL DEFAULT '',
                final_text TEXT NOT NULL DEFAULT '',
                duration_ms INTEGER NOT NULL DEFAULT 0,
                status TEXT NOT NULL DEFAULT 'recording'
            )
        """.trimIndent())
        db.execSQL("CREATE INDEX lectures_timestamp ON lectures(timestamp DESC)")
    }

    private val lectureDirectory: File get() = File(context.filesDir, "lectures").apply { mkdirs() }

    fun lectureFile(fileName: String): File {
        require(LectureAudio.isRecordingName(fileName)) { "Invalid lecture file" }
        return File(lectureDirectory, fileName)
    }

    fun addLecture(file: File, title: String, status: String = "recording"): Long {
        val id = insertLecture(file, title, status, System.currentTimeMillis(), 0)
        pruneAndGetCutoff()
        return id
    }

    fun recoverLectures() {
        val recordedNames = readableDatabase.query("lectures", arrayOf("file_name"), null, null, null, null, null)
            .use { cursor -> buildSet { while (cursor.moveToNext()) add(cursor.getString(0)) } }
        for (file in LectureAudio.unlistedRecordings(lectureDirectory, recordedNames)) {
            insertLecture(file, "Recovered recording", "failed", file.lastModified(), LectureAudio.durationMs(file))
        }
    }

    private fun insertLecture(file: File, title: String, status: String, timestamp: Long, durationMs: Long): Long {
        require(file.canonicalFile.parentFile == lectureDirectory.canonicalFile) { "Invalid lecture location" }
        val stored = lectureStatus(status)?.stored
            ?: throw IllegalArgumentException("Unknown lecture status.")
        return writableDatabase.insertOrThrow("lectures", null, ContentValues().apply {
            put("timestamp", timestamp)
            put("title", title.take(100))
            put("file_name", file.name)
            put("duration_ms", durationMs)
            put("status", stored)
        })
    }

    fun updateLecture(id: Long, raw: String, finalText: String, durationMs: Long, status: String) {
        val next = lectureStatus(status)
            ?: throw IllegalArgumentException("Unknown lecture status.")
        val allowed = next.predecessors()
        check(allowed.isNotEmpty()) { "Cannot move a lecture to ${next.stored}." }
        val placeholders = allowed.joinToString(",") { "?" }
        val args = Array(allowed.size + 1) { index ->
            if (index == 0) id.toString() else allowed[index - 1].stored
        }
        val updated = writableDatabase.update("lectures", ContentValues().apply {
            put("raw_text", raw)
            put("final_text", finalText)
            put("duration_ms", durationMs.coerceAtLeast(0))
            put("status", next.stored)
        }, "id = ? AND status IN ($placeholders)", args)
        if (updated == 1) return
        val current = storedLecture(id) ?: error("Lecture was deleted.")
        // a matching status with identical text changes nothing, so SQLite
        // reports zero rows. an illegal status still throws from moveTo.
        val from = lectureStatus(current.status)
            ?: error("Cannot move a lecture from ${current.status} to ${next.stored}.")
        from.moveTo(next)
        return
    }

    fun lecture(id: Long): LectureRecord? = storedLecture(id, retentionCutoff())

    fun storedLecture(id: Long, cutoff: Long = Long.MIN_VALUE): LectureRecord? = readableDatabase.query(
        "lectures", arrayOf("id", "timestamp", "title", "file_name", "raw_text", "final_text", "duration_ms", "status"),
        "id = ? AND timestamp >= ?", arrayOf(id.toString(), cutoff.toString()), null, null, null, "1",
    ).use { cursor -> if (cursor.moveToFirst()) lectureFromCursor(cursor) else null }

    fun lectures(limit: Int = 50): List<LectureRecord> {
        val cutoff = pruneAndGetCutoff()
        return readableDatabase.query(
            "lectures", arrayOf("id", "timestamp", "title", "file_name", "raw_text", "final_text", "duration_ms", "status"),
            "timestamp >= ?", arrayOf(cutoff.toString()), null, null, "timestamp DESC, id DESC", limit.coerceIn(1, 100).toString(),
        ).use { cursor -> buildList { while (cursor.moveToNext()) add(lectureFromCursor(cursor)) } }
    }

    private fun lectureFromCursor(cursor: android.database.Cursor) = LectureRecord(
        cursor.getLong(0), cursor.getLong(1), cursor.getString(2), cursor.getString(3),
        cursor.getString(4), cursor.getString(5), cursor.getLong(6), cursor.getString(7),
    )

    fun renameLecture(id: Long, title: String) {
        val trimmed = title.trim()
        require(trimmed.isNotEmpty()) { "Enter a title." }
        require(trimmed.length <= 200) { "Keep the title under 200 characters." }
        writableDatabase.update("lectures", ContentValues().apply { put("title", trimmed) },
            "id = ?", arrayOf(id.toString()))
    }

    fun deleteLecture(id: Long) {
        val record = storedLecture(id) ?: return
        val audio = lectureFile(record.fileName)
        check(audio.delete() || !audio.exists()) { "Could not delete the saved audio. Try again." }
        writableDatabase.delete("lectures", "id = ?", arrayOf(id.toString()))
    }

    fun add(raw: String, finalText: String, durationMs: Long): Long {
        val id = writableDatabase.insertOrThrow("dictations", null, ContentValues().apply {
            put("timestamp", System.currentTimeMillis())
            put("raw_text", raw)
            put("final_text", finalText)
            put("duration_ms", durationMs.coerceAtLeast(0))
        })
        pruneAndGetCutoff()
        return id
    }

    private fun pruneAndGetCutoff(): Long = retentionCutoff().also { cutoff ->
        runCatching { pruneBefore(cutoff) }
            .onFailure { Diagnostics.warn("history", "could not remove expired history", it) }
    }

    fun lectureRetentionRemainingMs(timestamp: Long): Long? =
        retentionCutoff().takeUnless { it == Long.MIN_VALUE }?.let { timestamp - it + 1 }

    fun pruneExpired() = pruneBefore(retentionCutoff())

    fun pruneOlderThan(days: Int) = pruneBefore(retentionCutoff(days))

    private fun retentionCutoff(days: Int = settings.historyRetentionDays): Long =
        if (days == 0) Long.MIN_VALUE else System.currentTimeMillis() - days * 86_400_000L

    private fun pruneBefore(cutoff: Long) {
        if (cutoff == Long.MIN_VALUE) return
        settings.removeExpiredLatestTranscript(cutoff)
        writableDatabase.delete("dictations", "timestamp < ?", arrayOf(cutoff.toString()))
        val expired = readableDatabase.query("lectures", arrayOf("id"), "timestamp < ?",
            arrayOf(cutoff.toString()), null, null, null).use { cursor ->
            buildList { while (cursor.moveToNext()) add(cursor.getLong(0)) }
        }
        synchronized(LectureService) {
            expired.filterNot { LectureService.state.value.isActive(it) }.forEach { id ->
                runCatching { deleteLecture(id) }
                    .onFailure { Diagnostics.warn("history", "could not remove expired lecture audio", it) }
            }
        }
    }

    fun recent(limit: Int = 50): List<DictationRecord> {
        val cutoff = pruneAndGetCutoff()
        return readableDatabase.query(
            "dictations", arrayOf("id", "timestamp", "raw_text", "final_text", "duration_ms"),
            "timestamp >= ?", arrayOf(cutoff.toString()), null, null, "timestamp DESC, id DESC", limit.coerceIn(1, 100).toString(),
        ).use { cursor ->
            buildList {
                while (cursor.moveToNext()) add(DictationRecord(
                    cursor.getLong(0), cursor.getLong(1), cursor.getString(2), cursor.getString(3), cursor.getLong(4),
                ))
            }
        }
    }

    fun updateDictation(id: Long, finalText: String) {
        writableDatabase.update("dictations", ContentValues().apply { put("final_text", finalText) },
            "id = ?", arrayOf(id.toString()))
    }

    fun delete(id: Long) {
        writableDatabase.delete("dictations", "id = ?", arrayOf(id.toString()))
    }

    fun contains(id: Long): Boolean = readableDatabase.query(
        "dictations", arrayOf("id"), "id = ?", arrayOf(id.toString()), null, null, null, "1",
    ).use { it.moveToFirst() }

    fun localIdForLegacy(legacyId: Long): Long? = readableDatabase.query(
        "dictations", arrayOf("id"), "legacy_id = ?", arrayOf(legacyId.toString()), null, null, null, "1",
    ).use { if (it.moveToFirst()) it.getLong(0) else null }

    fun writeMigrationRecords(writer: JsonWriter) {
        writer.beginArray()
        readableDatabase.query("dictations", arrayOf("id", "timestamp", "raw_text", "final_text", "duration_ms"),
            null, null, null, null, "id ASC").use { cursor ->
            while (cursor.moveToNext()) {
                writer.beginObject()
                writer.name("id").value(cursor.getLong(0))
                writer.name("timestamp").value(cursor.getLong(1))
                writer.name("raw_text").value(cursor.getString(2))
                writer.name("final_text").value(cursor.getString(3))
                writer.name("duration_ms").value(cursor.getLong(4))
                writer.endObject()
            }
        }
        writer.endArray()
    }

    fun importMigrationRecords(reader: JsonReader): Int {
        val db = writableDatabase
        var added = 0
        db.beginTransaction()
        try {
            reader.beginArray()
            while (reader.hasNext()) {
                reader.beginObject()
                require(reader.nextName() == "id")
                val legacyId = reader.nextLong()
                require(reader.nextName() == "timestamp")
                val timestamp = reader.nextLong()
                require(reader.nextName() == "raw_text")
                val raw = reader.nextString()
                require(reader.nextName() == "final_text")
                val finalText = reader.nextString()
                require(reader.nextName() == "duration_ms")
                val durationMs = reader.nextLong()
                reader.endObject()
                require(legacyId > 0 && timestamp > 0 && durationMs >= 0)
                val inserted = db.insertWithOnConflict("dictations", null, ContentValues().apply {
                    put("legacy_id", legacyId)
                    put("timestamp", timestamp)
                    put("raw_text", raw)
                    put("final_text", finalText)
                    put("duration_ms", durationMs)
                }, SQLiteDatabase.CONFLICT_IGNORE)
                if (inserted > 0) added++
            }
            reader.endArray()
            db.setTransactionSuccessful()
        } finally {
            db.endTransaction()
        }
        return added
    }

    fun writeExport(writer: JsonWriter) {
        val cutoff = pruneAndGetCutoff()
        writer.beginObject()
        writer.name("version").value(2)
        writer.name("exported_at").value(System.currentTimeMillis())
        writer.name("dictations").beginArray()
        readableDatabase.query("dictations", arrayOf("timestamp", "raw_text", "final_text", "duration_ms"),
            "timestamp >= ?", arrayOf(cutoff.toString()), null, null, "timestamp DESC, id DESC").use { cursor ->
            while (cursor.moveToNext()) {
                writer.beginObject()
                writer.name("timestamp").value(cursor.getLong(0))
                writer.name("raw_text").value(cursor.getString(1))
                writer.name("final_text").value(cursor.getString(2))
                writer.name("duration_ms").value(cursor.getLong(3))
                writer.endObject()
            }
        }
        writer.endArray()
        writer.name("lectures").beginArray()
        readableDatabase.query("lectures", arrayOf("timestamp", "title", "raw_text", "final_text", "duration_ms", "status"),
            "timestamp >= ?", arrayOf(cutoff.toString()), null, null, "timestamp DESC, id DESC").use { cursor ->
            while (cursor.moveToNext()) {
                writer.beginObject()
                writer.name("timestamp").value(cursor.getLong(0))
                writer.name("title").value(cursor.getString(1))
                writer.name("raw_text").value(cursor.getString(2))
                writer.name("final_text").value(cursor.getString(3))
                writer.name("duration_ms").value(cursor.getLong(4))
                writer.name("status").value(cursor.getString(5))
                writer.endObject()
            }
        }
        writer.endArray().endObject()
        writer.flush()
    }

    fun stats(): DictationStats {
        val cutoff = pruneAndGetCutoff()
        return readableDatabase.query(
            "dictations", arrayOf("timestamp", "raw_text", "final_text", "duration_ms"),
            "timestamp >= ?", arrayOf(cutoff.toString()), null, null, null,
        ).use { cursor ->
            calculateStats(sequence {
                while (cursor.moveToNext()) {
                    yield(DictationRecord(0, cursor.getLong(0), cursor.getString(1), cursor.getString(2), cursor.getLong(3)))
                }
            }, System.currentTimeMillis())
        }
    }
}

internal fun calculateStats(
    records: Sequence<DictationRecord>,
    nowMs: Long,
    zone: TimeZone = TimeZone.getDefault(),
): DictationStats {
    fun mondayOf(timestamp: Long): Long = Calendar.getInstance(zone).apply {
        timeInMillis = timestamp
        add(Calendar.DAY_OF_YEAR, -((get(Calendar.DAY_OF_WEEK) + 5) % 7))
        set(Calendar.HOUR_OF_DAY, 0)
        set(Calendar.MINUTE, 0)
        set(Calendar.SECOND, 0)
        set(Calendar.MILLISECOND, 0)
    }.timeInMillis

    class WeekBucket(var words: Int = 0, var rawWords: Int = 0, var durationMs: Long = 0)
    val currentMonday = Calendar.getInstance(zone).apply { timeInMillis = mondayOf(nowMs) }
    val weekStarts = (7 downTo 0).map { offset ->
        (currentMonday.clone() as Calendar).apply { add(Calendar.WEEK_OF_YEAR, -offset) }.timeInMillis
    }
    val buckets = weekStarts.associateWith { WeekBucket() }
    var totalWords = 0
    var rawWords = 0
    var durationMs = 0L
    var recordingsWithDuration = 0
    var dictations = 0

    val boundaries = BreakIterator.getWordInstance()
    for (record in records) {
        val words = countWords(record.finalText, boundaries)
        if (words == 0) continue
        totalWords += words
        dictations++
        val bucket = buckets[mondayOf(record.timestamp)]
        if (bucket != null) bucket.words += words
        val rawCount = countWords(record.raw, boundaries)
        if (record.durationMs > 0 && rawCount > 0) {
            rawWords += rawCount
            durationMs += record.durationMs
            recordingsWithDuration++
            if (bucket != null) {
                bucket.rawWords += rawCount
                bucket.durationMs += record.durationMs
            }
        }
    }

    val weeks = weekStarts.map { start ->
        val bucket = buckets.getValue(start)
        WeekStats(start, bucket.words, if (bucket.durationMs > 0)
            (bucket.rawWords * 60_000.0 / bucket.durationMs).roundToInt() else null)
    }
    val current = weeks.last().words
    val previous = weeks[weeks.lastIndex - 1].words
    return DictationStats(
        totalWords = totalWords,
        thisWeekWords = current,
        previousWeekWords = previous,
        dictations = dictations,
        recordedMinutes = durationMs / 60_000.0,
        recordedWpm = if (durationMs > 0) (rawWords * 60_000.0 / durationMs).roundToInt() else null,
        recordingsWithDuration = recordingsWithDuration,
        weekOverWeekPercent = if (previous > 0) (current - previous) * 100.0 / previous else null,
        weeks = weeks,
    )
}

private fun countWords(value: String, boundaries: BreakIterator): Int {
    boundaries.setText(value)
    var count = 0
    var start = boundaries.first()
    var end = boundaries.next()
    while (end != BreakIterator.DONE) {
        var index = start
        while (index < end) {
            val codePoint = value.codePointAt(index)
            if (Character.isLetterOrDigit(codePoint)) {
                count++
                break
            }
            index += Character.charCount(codePoint)
        }
        start = end
        end = boundaries.next()
    }
    return count
}
