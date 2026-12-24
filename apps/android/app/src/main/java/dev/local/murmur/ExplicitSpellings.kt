package dev.local.murmur

private val explicitSpellingPattern = Regex(
    """(?<![\p{L}\p{N}_])(\p{L}+)[ \t]*([,–—-]?)[ \t]+(?i:spelled|spelt)[ \t]+([A-Za-z](?:[ \t]*-[ \t]*[A-Za-z])+|[A-Z](?:[ \t]+[A-Z])+)\b""",
)
private val literalWordPattern = Regex("""(?i)(?<![\p{L}\p{N}_])(?:literal|literally)(?![\p{L}\p{N}_])""")
private val ambiguousSpellingWords = setOf(
    "i", "you", "he", "she", "it", "we", "they", "is", "are", "was", "were", "be", "been", "being",
)

internal fun prepareExplicitSpellings(raw: String): Pair<String, List<String>> {
    if (raw.any { it == '"' || it == '“' || it == '”' || it == '`' }) return raw to emptyList()
    raw.forEachIndexed { index, character ->
        if (character == '\'' || character == '‘' || character == '’') {
            val insideWord = index > 0 && index + 1 < raw.length &&
                raw[index - 1].isLetterOrDigit() && raw[index + 1].isLetterOrDigit()
            if (!insideWord) return raw to emptyList()
        }
    }
    if (literalWordPattern.containsMatchIn(raw)) return raw to emptyList()

    val prepared = StringBuilder(raw.length)
    val correctedWords = mutableListOf<String>()
    var copiedThrough = 0
    for (match in explicitSpellingPattern.findAll(raw)) {
        if (correctedWords.size == 16) break
        val word = match.groupValues[1]
        if (word.lowercase() in ambiguousSpellingWords) continue
        val wordStart = match.groups[1]!!.range.first
        if (wordStart > 0 && raw[wordStart - 1] in "@./:_-'‘’") continue

        val separator = match.groupValues[2]
        val sequence = match.groupValues[3]
        val letters = sequence.filter { it in 'A'..'Z' || it in 'a'..'z' }
        if (letters.length > 32) continue
        if (separator.isEmpty() && !isSimilarSpelling(word, letters)) continue

        val matchEnd = match.range.last + 1
        val tail = raw.substring(matchEnd).trimStart()
        if (tail.startsWith('-') ||
            (tail.firstOrNull()?.isAsciiLetter() == true &&
                (tail.length == 1 || tail[1].isWhitespace() || tail[1] == '-'))
        ) continue
        if ('-' !in sequence && letters.last() in "AI" && tail.firstOrNull()?.isLetter() == true) continue

        val replacement = when {
            word.all(Char::isUpperCase) -> letters.uppercase()
            word.first().isUpperCase() -> letters.lowercase().replaceFirstChar(Char::uppercaseChar)
            else -> letters.lowercase()
        }
        var replacementEnd = matchEnd
        if (raw.getOrNull(replacementEnd) == ',') replacementEnd++
        prepared.append(raw, copiedThrough, match.range.first)
        prepared.append(replacement)
        correctedWords += replacement
        copiedThrough = replacementEnd
    }
    if (correctedWords.isEmpty()) return raw to emptyList()
    prepared.append(raw, copiedThrough, raw.length)
    return prepared.toString() to correctedWords
}

internal fun containsExplicitSpellings(
    text: String,
    prepared: String,
    correctedWords: List<String>,
): Boolean =
    correctedWords.distinctBy { it.lowercase() }.all { word ->
        val pattern = Regex(
            """(?<![\p{L}\p{N}_])${Regex.escape(word)}(?![\p{L}\p{N}_])""",
            RegexOption.IGNORE_CASE,
        )
        pattern.findAll(text).count() >= pattern.findAll(prepared).count()
    }

private fun Char.isAsciiLetter(): Boolean = this in 'A'..'Z' || this in 'a'..'z'

private fun isSimilarSpelling(guess: String, spelling: String): Boolean {
    val left = guess.lowercase().codePoints().toArray()
    val right = spelling.lowercase().codePoints().toArray()
    if (left.size > 32 || right.size > 32) return false

    var previous = IntArray(right.size + 1) { it }
    for (leftIndex in left.indices) {
        val current = IntArray(right.size + 1)
        current[0] = leftIndex + 1
        for (rightIndex in right.indices) {
            current[rightIndex + 1] = minOf(
                current[rightIndex] + 1,
                previous[rightIndex + 1] + 1,
                previous[rightIndex] + if (left[leftIndex] == right[rightIndex]) 0 else 1,
            )
        }
        previous = current
    }
    return previous[right.size] <= maxOf(left.size, right.size) / 2
}
