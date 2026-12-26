package dev.miniphant.app.ui

import androidx.annotation.DrawableRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import dev.miniphant.app.R
import uniffi.mphant_ffi.StepKind
import uniffi.mphant_ffi.agentIcon
import uniffi.mphant_ffi.fileIcon
import uniffi.mphant_ffi.stepIcon

/** The icons the client core chooses among, by their names in `design/icons`. */
private val chosen = mapOf(
    "terminal" to R.drawable.ic_terminal,
    "file-pen" to R.drawable.ic_file_pen,
    "search" to R.drawable.ic_search,
    "globe" to R.drawable.ic_globe,
    "bot" to R.drawable.ic_bot,
    "list-todo" to R.drawable.ic_list_todo,
    "plug" to R.drawable.ic_plug,
    "archive" to R.drawable.ic_archive,
    "message-circle-question" to R.drawable.ic_message_circle_question,
    "file" to R.drawable.ic_file,
    "file-text" to R.drawable.ic_file_text,
    "file-code" to R.drawable.ic_file_code,
    "file-image" to R.drawable.ic_file_image,
    "file-json" to R.drawable.ic_file_json,
    "file-lock" to R.drawable.ic_file_lock,
    "file-archive" to R.drawable.ic_file_archive,
    "agent-shell" to R.drawable.ic_agent_shell,
    "agent-claude" to R.drawable.ic_agent_claude,
    "agent-codex" to R.drawable.ic_agent_codex,
    "agent-omp" to R.drawable.ic_agent_omp,
    "agent-opencode" to R.drawable.ic_agent_opencode,
    "agent-grok" to R.drawable.ic_agent_grok,
    "agent-gemini" to R.drawable.ic_agent_gemini,
    "agent-copilot" to R.drawable.ic_agent_copilot,
    "agent-cursor" to R.drawable.ic_agent_cursor,
    "agent-amp" to R.drawable.ic_agent_amp,
)

@DrawableRes
fun iconOfStep(kind: StepKind): Int = chosen[stepIcon(kind)] ?: R.drawable.ic_plug

@DrawableRes
fun iconOfFile(path: String): Int = chosen[fileIcon(path)] ?: R.drawable.ic_file

/** The mark of [agent], of a shell without one, or two letters for one that has none. Its name stands beside it, so a screen reader passes over it. */
@Composable
fun AgentMark(agent: String?, modifier: Modifier = Modifier, size: Dp = Theme.size.smallIcon, tint: Color = Theme.colors.secondary) {
    val icon = remember(agent) { chosen[agentIcon(agent)] }
    if (icon != null) {
        Icon(painterResource(icon), null, modifier.size(size), tint = tint)
    } else {
        Box(modifier.size(size).clearAndSetSemantics {}, contentAlignment = Alignment.Center) {
            val letters = with(LocalDensity.current) { (size * 0.62f).toSp() }
            Text(
                agent.orEmpty().take(2),
                style = Theme.type.label.copy(fontSize = letters, lineHeight = letters, fontWeight = FontWeight.SemiBold),
                color = tint,
                maxLines = 1,
                softWrap = false,
            )
        }
    }
}

/** An agent's mark on a tile, as rows and cards of sessions begin. */
@Composable
fun AgentTile(agent: String?, modifier: Modifier = Modifier, size: Dp = Theme.size.tile) {
    Box(
        modifier.size(size).background(Theme.colors.fill, RoundedCornerShape(Theme.radius.field)),
        contentAlignment = Alignment.Center,
    ) {
        AgentMark(agent, size = size / 2, tint = Theme.colors.ink)
    }
}
