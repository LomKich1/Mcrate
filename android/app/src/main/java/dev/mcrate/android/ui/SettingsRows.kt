package dev.mcrate.android

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.snap
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.selection.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.lerp

internal data class Setting(
    val icon: ImageVector, val title: String, val detail: String,
    val checked: Boolean? = null, val action: (() -> Unit)? = null,
)

/// Внешние углы общие для группы, внутренние раскрываются под пальцем.
@Composable
internal fun SettingsGroup(title: String, vararg rows: Setting) {
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        SectionTitle(title)
        rows.forEachIndexed { index, row -> key(row.title) { Preference(row, index == 0, index == rows.lastIndex) } }
    }
}

@Composable
internal fun SectionTitle(title: String) {
    Text(title, Modifier.padding(start = 16.dp, bottom = 6.dp), style = MaterialTheme.typography.labelLarge,
        fontWeight = FontWeight.Bold, color = MaterialTheme.colorScheme.primary)
}

@Composable
private fun Preference(row: Setting, first: Boolean, last: Boolean) {
    val source = remember { MutableInteractionSource() }
    val progress = if (row.checked == null) pressProgress(source) else null
    val inner = lerp(4.dp, Metrics.cardRadius, progress?.value?.coerceIn(0f, 1f) ?: 0f)
    val top = if (first) Metrics.cardRadius else inner
    val bottom = if (last) Metrics.cardRadius else inner
    val colors = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(top, top, bottom, bottom)
    val input = when {
        row.action == null -> Modifier
        row.checked != null -> Modifier.toggleable(row.checked, interactionSource = source, indication = null, role = Role.Switch) { row.action() }
        else -> Modifier.clickable(interactionSource = source, indication = pressRipple(), role = Role.Button, onClick = row.action)
    }
    val press = if (progress != null) Modifier.squish(progress) else Modifier
    Row(Modifier.fillMaxWidth().then(press).clip(shape).background(colors.surfaceContainer).then(input)
        .heightIn(min = 72.dp).padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        Box(Modifier.size(40.dp).background(colors.primary.copy(.12f), CircleShape), contentAlignment = Alignment.Center) {
            Icon(row.icon, null, Modifier.size(21.dp), tint = colors.primary)
        }
        Column(Modifier.weight(1f)) {
            Text(row.title, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
            Text(row.detail, color = colors.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)
        }
        if (row.checked != null) {
            Switch(checked = row.checked, onCheckedChange = null, interactionSource = source, thumbContent = {
                Icon(if (row.checked) Icons.Rounded.Check else Icons.Rounded.Close, null, Modifier.size(SwitchDefaults.IconSize))
            })
        } else if (row.action != null) Icon(Icons.Rounded.ChevronRight, null, tint = colors.onSurfaceVariant)
    }
}

/// Смена формы выделенной кнопки и цвета идёт на разных пружинах Material 3 Expressive.
@Composable
internal fun Choices(title: String, options: List<String>, selected: Int, choose: (Int) -> Unit) {
    Column {
        SectionTitle(title)
        Row(Modifier.fillMaxWidth().selectableGroup(), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
            options.forEachIndexed { index, label ->
                val active = index == selected
                val colors = MaterialTheme.colorScheme
                val motion = MaterialTheme.motionScheme
                val radius by animateDpAsState(if (active) 28.dp else 6.dp,
                    if (LocalReduceMotion.current) snap() else motion.fastSpatialSpec(), label = "Форма выбора")
                val background by animateColorAsState(if (active) colors.primary else colors.surfaceContainerHigh,
                    if (LocalReduceMotion.current) snap() else motion.fastEffectsSpec(), label = "Цвет выбора")
                val start = if (index == 0) 28.dp else radius.coerceAtLeast(0.dp)
                val end = if (index == options.lastIndex) 28.dp else radius.coerceAtLeast(0.dp)
                val source = remember { MutableInteractionSource() }
                Box(Modifier.weight(1f).squish(pressProgress(source)).clip(RoundedCornerShape(start, end, end, start))
                    .background(background).selectable(active, interactionSource = source, indication = pressRipple(), role = Role.RadioButton) { choose(index) }
                    .heightIn(min = Metrics.touch).padding(6.dp), contentAlignment = Alignment.Center) {
                    Text(label, style = MaterialTheme.typography.labelLarge, fontWeight = if (active) FontWeight.Bold else FontWeight.Normal,
                        color = if (active) colors.onPrimary else colors.onSurface,
                        textAlign = androidx.compose.ui.text.style.TextAlign.Center)
                }
            }
        }
    }
}
