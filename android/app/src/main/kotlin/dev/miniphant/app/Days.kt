package dev.miniphant.app

/** The weekdays a routine runs on, as people name them. */
enum class Days { Every, Weekdays, Weekends, Some }

private val ORDER = listOf("mon", "tue", "wed", "thu", "fri", "sat", "sun")

/** How [days] (`mon` to `sun`, every day when empty) is said. */
fun daysOf(days: List<String>): Days {
    val set = days.toSet()
    return when (set) {
        emptySet<String>(), ORDER.toSet() -> Days.Every
        ORDER.take(5).toSet() -> Days.Weekdays
        ORDER.drop(5).toSet() -> Days.Weekends
        else -> Days.Some
    }
}

/** [days] in the order of the week, Monday first, each once. */
fun inWeekOrder(days: List<String>): List<String> = days.distinct().sortedBy { ORDER.indexOf(it) }
