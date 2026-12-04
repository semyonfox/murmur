package dev.local.murmur

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Test

class LectureStatusTest {
    @Test fun finishedLectureCannotReturnToProcessing() {
        // updateLecture used to accept any of the four status strings, so a
        // done row could be written back to processing and listed as interrupted.
        val error = assertThrows(IllegalStateException::class.java) {
            LectureStatus.Done.moveTo(LectureStatus.Processing)
        }
        assertEquals("Cannot move a lecture from done to processing.", error.message)
        assertFalse(LectureStatus.Processing.predecessors().contains(LectureStatus.Done))
    }

    @Test fun finishedLectureCannotBeReopenedOrFailed() {
        assertThrows(IllegalStateException::class.java) {
            LectureStatus.Done.moveTo(LectureStatus.Recording)
        }
        assertThrows(IllegalStateException::class.java) {
            LectureStatus.Done.moveTo(LectureStatus.Failed)
        }
    }

    @Test fun failedLectureCannotLookInProgressAgain() {
        assertThrows(IllegalStateException::class.java) {
            LectureStatus.Failed.moveTo(LectureStatus.Processing)
        }
        assertThrows(IllegalStateException::class.java) {
            LectureStatus.Failed.moveTo(LectureStatus.Recording)
        }
    }

    @Test fun liveLectureTransitionsStayLegal() {
        assertEquals(LectureStatus.Processing, LectureStatus.Recording.moveTo(LectureStatus.Processing))
        assertEquals(LectureStatus.Done, LectureStatus.Recording.moveTo(LectureStatus.Done))
        assertEquals(LectureStatus.Failed, LectureStatus.Recording.moveTo(LectureStatus.Failed))
        assertEquals(LectureStatus.Processing, LectureStatus.Processing.moveTo(LectureStatus.Processing))
        assertEquals(LectureStatus.Done, LectureStatus.Processing.moveTo(LectureStatus.Done))
        assertEquals(LectureStatus.Failed, LectureStatus.Processing.moveTo(LectureStatus.Failed))
        assertEquals(LectureStatus.Done, LectureStatus.Failed.moveTo(LectureStatus.Done))
        assertEquals(LectureStatus.Failed, LectureStatus.Failed.moveTo(LectureStatus.Failed))
        assertEquals(LectureStatus.Done, LectureStatus.Done.moveTo(LectureStatus.Done))
    }
}
