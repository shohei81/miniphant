package dev.miniphant.app

import android.content.res.Resources
import android.text.format.DateFormat
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.abs
import kotlin.math.roundToLong
import uniffi.mphant_ffi.ExtraKind
import uniffi.mphant_ffi.Quota
import uniffi.mphant_ffi.QuotaExtra
import uniffi.mphant_ffi.QuotaWindow
import uniffi.mphant_ffi.Spent
import uniffi.mphant_ffi.SpentSum
import uniffi.mphant_ffi.UsageSeen

/** From this age on, in seconds, numbers are pale and say how old they are. */
private const val OLD = 2 * 60 * 60L

/** How long ago [at] was, both in seconds since the Unix epoch, once that is long enough to matter. */
fun oldness(at: ULong, now: Long): Long? = (now - at.toLong()).takeIf { it > OLD }

/** How near the end of a limit is. */
enum class Nearness { Far, Near, Over }

fun nearness(leftPercent: Int): Nearness = when {
    leftPercent <= 5 -> Nearness.Over
    leftPercent <= 20 -> Nearness.Near
    else -> Nearness.Far
}

/** `$12.40`, `$50`, `1,234`; a currency without a sign here has its code behind it. */
fun amount(amount: Double, unit: String): String {
    val (sign, places) = when (unit) {
        "credits" -> "" to 0
        "USD" -> "$" to 2
        "EUR" -> "€" to 2
        "GBP" -> "£" to 2
        "JPY" -> "¥" to 0
        else -> return number(amount, 2) + " $unit"
    }
    return sign + number(amount, places)
}

/** In the form everybody reads, without empty cents. */
private fun number(number: Double, places: Int): String =
    String.format(Locale.ROOT, "%,.${places}f", number.coerceAtLeast(0.0)).removeSuffix(".00")

/** A number of tokens as Japanese counts them: `840`, `3.5万`, `120万`, `2億`. */
fun tokensInJapanese(count: ULong): String {
    val (size, sign) = when {
        count >= 100_000_000uL -> 100_000_000.0 to "億"
        count >= 10_000uL -> 10_000.0 to "万"
        else -> return count.toString()
    }
    val number = count.toDouble() / size
    val tenths = (number * 10).roundToLong()
    // One digit behind the point while there is one before it.
    return if (tenths >= 100 || tenths % 10 == 0L) "${number.roundToLong()}$sign" else "${tenths / 10}.${abs(tenths % 10)}$sign"
}

/** What is left of the limit the provider set to the money beside a plan, from 0 to 1; null without a limit. */
val QuotaExtra.share: Float?
    get() {
        val limit = limit?.takeIf { it > 0 } ?: return null
        val rest = left ?: used?.let { limit - it } ?: return null
        return (rest / limit).toFloat().coerceIn(0f, 1f)
    }

/** The money the provider reports in words; null for what this version does not know. */
fun QuotaExtra.says(resources: Resources): String? = when (kind) {
    ExtraKind.EXTRA -> used?.let { used ->
        val limit = limit
        if (limit == null) {
            resources.getString(R.string.usage_extra, amount(used, unit))
        } else {
            resources.getString(R.string.usage_extra_of, amount(used, unit), amount(limit, unit))
        }
    }
    ExtraKind.CREDITS -> left?.let { resources.getString(R.string.usage_credits, amount(it, unit)) }
    ExtraKind.UNKNOWN -> null
}

/** `$3.20 today · $41 this month`, in tokens where nothing has a price; null when nothing was used. */
fun Spent.says(resources: Resources, japanese: Boolean): String? = listOfNotNull(
    today.says(resources, japanese)?.let { resources.getString(R.string.usage_today, it) },
    month.says(resources, japanese)?.let { resources.getString(R.string.usage_month_sum, it) },
).joinToString(" · ").ifEmpty { null }

private fun SpentSum.says(resources: Resources, japanese: Boolean): String? =
    cost?.let { amount(it, "USD") } ?: if (tokens == 0uL) null else resources.tokens(tokens, japanese)

fun Resources.tokens(count: ULong, japanese: Boolean): String =
    getString(R.string.usage_tokens, if (japanese) tokensInJapanese(count) else tokens(count))

/** A window's name: `5 h`, `Week`, or with the models it alone counts, `Opus, Week`. */
fun QuotaWindow.name(resources: Resources): String {
    val minutes = minutes.toInt()
    val length = when {
        // A month has 28 to 31 days.
        minutes in 28 * 24 * 60..31 * 24 * 60 -> resources.getString(R.string.usage_month)
        minutes == 7 * 24 * 60 -> resources.getString(R.string.usage_week)
        minutes == 24 * 60 -> resources.getString(R.string.usage_day)
        minutes % 60 == 0 -> resources.getString(R.string.usage_hours, minutes / 60)
        else -> resources.getString(R.string.usage_minutes, minutes)
    }
    return models?.let { resources.getString(R.string.usage_models, it, length) } ?: length
}

/** When something at [at], in seconds since the Unix epoch, starts over: a time, with its day unless that is today. */
fun Resources.startsOver(at: ULong, now: Long): String {
    val zone = ZoneId.systemDefault()
    val locale = configuration.locales[0]
    val then = Instant.ofEpochSecond(at.toLong()).atZone(zone)
    val today = Instant.ofEpochSecond(now).atZone(zone).toLocalDate()
    val pattern = DateFormat.getBestDateTimePattern(locale, if (then.toLocalDate() == today) "jm" else "EEEMMMdjm")
    return getString(R.string.usage_starts_over, DateTimeFormatter.ofPattern(pattern, locale).format(then))
}

/** `3 min ago`. */
fun Resources.ago(seconds: Long): String = when {
    seconds < 60 -> getString(R.string.ago_now)
    seconds < 3600 -> getString(R.string.ago_minutes, (seconds / 60).toInt())
    seconds < 86400 -> getString(R.string.ago_hours, (seconds / 3600).toInt())
    else -> getString(R.string.ago_days, (seconds / 86400).toInt())
}

/** Who read the quota last, and who else spends it. [name] is that of a machine, null once the phone has it no more. */
fun Quota.readBy(resources: Resources, now: Long, name: (String) -> String?): String? {
    val last = seen.firstOrNull() ?: return null
    val read = resources.getString(R.string.usage_read, resources.ago(now - last.asOf.toLong()), last.says(resources, name))
    if (seen.size == 1) return read
    return resources.getString(R.string.usage_also, read, seen.drop(1).says(resources, name))
}

/** `Claude Code on studio, Oh My Pi on mini`. */
fun List<UsageSeen>.says(resources: Resources, name: (String) -> String?): String =
    joinToString(resources.getString(R.string.list_comma)) { it.says(resources, name) }

private fun UsageSeen.says(resources: Resources, name: (String) -> String?): String {
    // Its name in full, as nothing here shows its mark.
    val harness = if (harness == "omp") "Oh My Pi" else agentName(harness)
    return name(machine)?.let { resources.getString(R.string.usage_on, harness, it) } ?: harness
}
