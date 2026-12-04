package dev.local.murmur

// stored lecture status. updates go through moveTo. a finished row that
// returns to processing or recording is shown as interrupted, and a retry
// then replaces the transcript.
internal enum class LectureStatus {
    Recording,
    Processing,
    Done,
    Failed,
}

internal val LectureStatus.stored: String
    get() = when (this) {
        LectureStatus.Recording -> "recording"
        LectureStatus.Processing -> "processing"
        LectureStatus.Done -> "done"
        LectureStatus.Failed -> "failed"
    }

internal fun LectureStatus.advance(next: LectureStatus): LectureStatus? = when (this) {
    LectureStatus.Recording -> when (next) {
        LectureStatus.Processing, LectureStatus.Done, LectureStatus.Failed -> next
        LectureStatus.Recording -> null
    }
    LectureStatus.Processing -> when (next) {
        LectureStatus.Processing, LectureStatus.Done, LectureStatus.Failed -> next
        LectureStatus.Recording -> null
    }
    LectureStatus.Failed -> when (next) {
        LectureStatus.Failed, LectureStatus.Done -> next
        LectureStatus.Recording, LectureStatus.Processing -> null
    }
    LectureStatus.Done -> when (next) {
        LectureStatus.Done -> next
        LectureStatus.Recording, LectureStatus.Processing, LectureStatus.Failed -> null
    }
}

internal fun LectureStatus.moveTo(next: LectureStatus): LectureStatus =
    advance(next) ?: error("Cannot move a lecture from $stored to ${next.stored}.")

// statuses that may legally be updated to this one, including staying put
// where a later part rewrites the same row.
internal fun LectureStatus.predecessors(): List<LectureStatus> =
    LectureStatus.entries.filter { from -> from.advance(this) != null }

internal fun lectureStatus(value: String): LectureStatus? =
    LectureStatus.entries.firstOrNull { it.stored == value }
