package dev.miniphant.app

import uniffi.mphant_ffi.DiffTurn

/**
 * One choice of what a session's Diff shows: the working tree against HEAD
 * when [turn] is null, else that turn. [files] is how many files it changed,
 * when known: for the working tree only while it is the one shown, for a
 * turn once it ended.
 */
data class DiffChoice(val turn: UInt?, val files: Int?)

/** The working tree, then the turns the hub saw, newest first. */
fun diffChoices(turns: List<DiffTurn>, shown: UInt?, shownFiles: Int?): List<DiffChoice> =
    listOf(DiffChoice(null, shownFiles.takeIf { shown == null })) +
        turns.asReversed().map { DiffChoice(it.number, it.files?.toInt()) }
