package dev.local.murmur

internal enum class BubblePhase {
    IDLE, RECORDING, STOPPING, TRANSCRIBING, CLEANING, MESSAGE,
}

internal class BubbleDictation {
    private data class State(val session: Long, val phase: BubblePhase)

    // transitions run on the main thread. the transcript worker reads the current session
    @Volatile private var state = State(0L, BubblePhase.IDLE)

    val session: Long get() = state.session
    val phase: BubblePhase get() = state.phase
    val active: Boolean get() = phase != BubblePhase.IDLE && phase != BubblePhase.MESSAGE

    fun start(): Long? {
        if (active) return null
        val next = session + 1
        state = State(next, BubblePhase.RECORDING)
        return next
    }

    fun moveTo(session: Long, next: BubblePhase): Boolean {
        val current = state
        if (session != current.session) return false
        val allowed = when (current.phase) {
            BubblePhase.IDLE -> false
            BubblePhase.RECORDING -> next == BubblePhase.STOPPING || next == BubblePhase.TRANSCRIBING || next == BubblePhase.MESSAGE
            BubblePhase.STOPPING -> next == BubblePhase.TRANSCRIBING || next == BubblePhase.MESSAGE
            BubblePhase.TRANSCRIBING -> next == BubblePhase.CLEANING || next == BubblePhase.MESSAGE
            BubblePhase.CLEANING -> next == BubblePhase.MESSAGE
            BubblePhase.MESSAGE -> next == BubblePhase.IDLE
        }
        if (!allowed) return false
        state = current.copy(phase = next)
        return true
    }

    fun cancel() {
        state = State(session + 1, BubblePhase.IDLE)
    }
}
