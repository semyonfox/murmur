package dev.local.murmur

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BubbleDictationTest {
    @Test fun cancellingAfterTheRecognizerFinishesRejectsLateDelivery() {
        val dictation = BubbleDictation()
        val first = requireNotNull(dictation.start())
        assertTrue(dictation.moveTo(first, BubblePhase.TRANSCRIBING))
        assertTrue(dictation.active)
        dictation.cancel()

        assertFalse(dictation.moveTo(first, BubblePhase.MESSAGE))
        assertEquals(BubblePhase.IDLE, dictation.phase)

        val second = requireNotNull(dictation.start())
        assertTrue(dictation.moveTo(second, BubblePhase.TRANSCRIBING))
        assertFalse(dictation.moveTo(first, BubblePhase.MESSAGE))
        assertTrue(dictation.moveTo(second, BubblePhase.MESSAGE))
    }

    @Test fun deliveryCanFinishOnceAfterStopAndCleanup() {
        val dictation = BubbleDictation()
        val session = requireNotNull(dictation.start())
        assertNull(dictation.start())
        assertTrue(dictation.moveTo(session, BubblePhase.STOPPING))
        assertTrue(dictation.moveTo(session, BubblePhase.TRANSCRIBING))
        assertTrue(dictation.moveTo(session, BubblePhase.CLEANING))
        assertTrue(dictation.moveTo(session, BubblePhase.MESSAGE))
        assertFalse(dictation.moveTo(session, BubblePhase.MESSAGE))
        assertFalse(dictation.active)
        assertTrue(dictation.moveTo(session, BubblePhase.IDLE))
        assertNotNull(dictation.start())
    }
}
