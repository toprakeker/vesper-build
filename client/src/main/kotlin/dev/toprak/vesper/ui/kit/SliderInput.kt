package dev.toprak.vesper.ui.kit

import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.PointerEventType
import androidx.compose.ui.input.pointer.changedToUp
import androidx.compose.ui.input.pointer.pointerInput

/**
 * One pointer handler for every slider (settings hub, VesperConfig, music volume): press = jump there and start
 * tracking, every move follows 1:1 (also outside the track: the pointer stays captured), release = commit once.
 *
 * Why not detectTap + detectHorizontalDrag (0.5.0): two detectors on one node raced for the same events (the tap
 * detector saw the drag as a cancelled tap, the drag one waited for touch slop first), and both captured the
 * callbacks of the first composition, so a slider inside a list whose rows were re-keyed on every value change lost
 * its gesture after the first frame. Here the callbacks are always the latest ([rememberUpdatedState]) and moves are
 * consumed, so the list never steals the drag to scroll.
 *
 * The mouse wheel steps the value while the slider has keyboard focus (click or Tab), otherwise it scrolls the page
 * as usual: a page full of sliders must stay scrollable.
 */
fun Modifier.sliderInput(
    enabled: Boolean,
    onPress: (x: Float, width: Float) -> Unit,
    onMove: (x: Float, width: Float) -> Unit,
    onRelease: () -> Unit,
    wheelActive: () -> Boolean = { false },
    onWheel: (steps: Int) -> Unit = {},
): Modifier = composed {
    val press by rememberUpdatedState(onPress)
    val move by rememberUpdatedState(onMove)
    val release by rememberUpdatedState(onRelease)
    val wheelOn by rememberUpdatedState(wheelActive)
    val wheel by rememberUpdatedState(onWheel)
    if (!enabled) this
    else this
        .pointerInput(Unit) {
            awaitEachGesture {
                val down = awaitFirstDown(requireUnconsumed = false)
                down.consume()
                press(down.position.x, size.width.toFloat())
                var ended = false
                while (!ended) {
                    val ev = awaitPointerEvent(PointerEventPass.Main)
                    val c = ev.changes.firstOrNull { it.id == down.id }
                    if (c == null || c.changedToUp() || !c.pressed) { c?.consume(); ended = true }
                    else {
                        if (c.position != c.previousPosition) move(c.position.x, size.width.toFloat())
                        c.consume()
                    }
                }
                release()
            }
        }
        .pointerInput(Unit) {
            awaitPointerEventScope {
                while (true) {
                    val ev = awaitPointerEvent(PointerEventPass.Main)
                    if (ev.type != PointerEventType.Scroll || !wheelOn()) continue
                    val c = ev.changes.firstOrNull() ?: continue
                    val dy = c.scrollDelta.y
                    if (dy == 0f) continue
                    // wheel up = more, like turning a knob
                    wheel(if (dy < 0) 1 else -1)
                    c.consume()
                }
            }
        }
}

/** The same press / 1:1 move / release handling in two dimensions (colour squares, hue bars). */
fun Modifier.pointInput(
    onPress: (x: Float, y: Float, w: Float, h: Float) -> Unit,
    onMove: (x: Float, y: Float, w: Float, h: Float) -> Unit,
    onRelease: () -> Unit,
): Modifier = composed {
    val press by rememberUpdatedState(onPress)
    val move by rememberUpdatedState(onMove)
    val release by rememberUpdatedState(onRelease)
    this.pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false)
            down.consume()
            press(down.position.x, down.position.y, size.width.toFloat(), size.height.toFloat())
            while (true) {
                val ev = awaitPointerEvent(PointerEventPass.Main)
                val c = ev.changes.firstOrNull { it.id == down.id }
                if (c == null || c.changedToUp() || !c.pressed) { c?.consume(); break }
                if (c.position != c.previousPosition) move(c.position.x, c.position.y, size.width.toFloat(), size.height.toFloat())
                c.consume()
            }
            release()
        }
    }
}
