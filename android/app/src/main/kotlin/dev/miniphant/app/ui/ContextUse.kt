package dev.miniphant.app.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import dev.miniphant.app.R
import dev.miniphant.app.isNearlyFull
import dev.miniphant.app.tokens
import uniffi.mphant_ffi.ContextUse

/** How full [context] is: [percent] where its size is known, else the tokens in it. A tap says it in tokens, and offers what shortens it. */
@Composable
fun ContextFigure(context: ContextUse, percent: Int?, onShorten: ((String) -> Unit)?) {
    var open by remember { mutableStateOf(false) }
    val used = tokens(context.tokens)
    val inTokens = context.window?.let { stringResource(R.string.context_tokens_of, used, tokens(it)) } ?: stringResource(R.string.context_tokens, used)
    val spoken = percent?.let { stringResource(R.string.context_full, it) } ?: inTokens
    Box {
        Box(
            Modifier
                .clip(Round)
                .clickable(role = Role.Button) { open = true }
                .heightIn(min = Theme.size.iconButton)
                .padding(horizontal = Theme.space.x10),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                percent?.let { stringResource(R.string.percent, it) } ?: used,
                Modifier.semantics { contentDescription = spoken },
                style = Theme.type.second,
                color = if (isNearlyFull(percent)) Theme.colors.attentionText else Theme.colors.secondary,
                maxLines = 1,
            )
        }
        Menu(open, onDismiss = { open = false }) {
            MenuLabel(inTokens)
            val command = context.compact
            if (command != null && onShorten != null) {
                MenuItem(
                    command,
                    onClick = {
                        open = false
                        onShorten(command)
                    },
                )
            }
        }
    }
}

/** Over the field once the context is nearly full: that it is, and the [command] that shortens it. */
@Composable
fun NearlyFull(percent: Int, command: String?, onShorten: ((String) -> Unit)?) {
    Row(
        Modifier
            .fillMaxWidth()
            .then(if (command != null && onShorten != null) Modifier.clickable(role = Role.Button) { onShorten(command) } else Modifier)
            .heightIn(min = Theme.size.iconButton)
            .padding(horizontal = Theme.space.x16),
        horizontalArrangement = Arrangement.spacedBy(Theme.space.x6),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(R.drawable.ic_gauge), null, Modifier.size(Theme.size.smallIcon), tint = Theme.colors.attention)
        Text(
            if (command == null) stringResource(R.string.context_full, percent) else stringResource(R.string.context_full_command, percent, command),
            style = Theme.type.second,
            color = Theme.colors.secondary,
        )
    }
}
