package dev.toprak.vesper.ui

import kotlin.math.atan
import kotlin.math.cos

/**
 * Mouse-look math for the menu player, kept free of Compose and Minecraft types so it is unit-tested
 * (`HeroLookTest`). All positions are in the same pixel space as the cursor (Compose root px = window px).
 *
 * 0.5.0 bug (cursor straight above the head, the face turned a little to the right): the head yaw was handed to
 * the renderer as a yaw *relative to the body*, and the body stands in a three-quarter rest turn (-26°), so a
 * "look straight ahead" of 0 still left the face turned with the body. Now the look is solved in camera space
 * (absolute yaw, 0 = facing the viewer) and the body's own yaw is subtracted before it goes to the renderer.
 */
internal object HeroLook {
    /** Rest pose: a three-quarter turn toward the play card, so the figure leads the eye to the primary action. */
    const val REST_YAW = -26f
    const val CAMERA_PITCH = 7f
    /** Feet sit at this fraction of the hero box height (renderer and ground shadow agree on it). */
    const val FEET = 0.955f
    /** Model height used to fit the box (1.8 body + hat layer + margin, in blocks). */
    private const val FIT_H = 1.8f + 0.0625f + 0.12f
    /** Pivot of the renderer's pose stack above the feet (blocks) and eye height (blocks). */
    private const val PIVOT = 0.9f + 0.0625f
    private const val EYE = 1.62f

    /** Cursor distance (in hero box heights) at which atan reaches 45°: smaller = more eager. */
    const val LOOK_REACH = 0.42f
    /** Degrees per radian of atan(cursor offset), like vanilla's InventoryScreen (20 / 20 / 20) but livelier. */
    const val HEAD_YAW_GAIN = 36f
    const val BODY_YAW_GAIN = 16f
    const val PITCH_GAIN = 30f
    /** How far the head may turn away from the body (vanilla's neck limit is about 75°). */
    const val NECK_LIMIT = 70f

    /** Model scale (px per block) for a target of [w] x [h] px: the renderer and [eye] share it. */
    fun modelSize(w: Float, h: Float): Float = minOf(h * FEET / FIT_H, w / 1.05f)

    /**
     * Where the model's eyes are on screen for a hero box at ([left], [top]) of [w] x [h] px. The head sits on the
     * body's vertical axis (yaw turns it in place, so x is the box centre); y follows the renderer's transform:
     * feet at [FEET], pivot [PIVOT] blocks up, eyes [EYE] blocks up, all tilted by [CAMERA_PITCH].
     */
    fun eye(left: Float, top: Float, w: Float, h: Float): FloatArray {
        val s = modelSize(w, h)
        val tilt = Math.toRadians(CAMERA_PITCH.toDouble())
        val pivotY = top + h * FEET - s * PIVOT
        val eyeY = pivotY - s * (EYE - PIVOT) * cos(tilt).toFloat()
        return floatArrayOf(left + w / 2f, eyeY)
    }

    /** Spring targets (radians of atan) for a cursor at ([cx], [cy]): > 0 yaw = cursor to the left, > 0 pitch = above. */
    fun target(cx: Float, cy: Float, left: Float, top: Float, w: Float, h: Float): FloatArray {
        val e = eye(left, top, w, h)
        val reach = h * LOOK_REACH
        return floatArrayOf(atan((e[0] - cx) / reach), atan((e[1] - cy) / reach))
    }

    /** One pose for the renderer. [headWorldYaw] = where the face points (0 = at the viewer). */
    class Pose(val headWorldYaw: Float, val headYaw: Float, val headPitch: Float, val bodyYaw: Float)

    /** From the (sprung) look values and the drag spin (degrees) to the renderer's pose. */
    fun pose(yaw: Float, pitch: Float, spin: Float): Pose {
        val world = (yaw * HEAD_YAW_GAIN).coerceIn(-55f, 55f)
        val body = REST_YAW + spin + yaw * BODY_YAW_GAIN
        // the renderer wants the head relative to the body; while the figure is spun by hand the neck limit
        // lets the head turn with the body instead of twisting all the way round
        val rel = (world - body).coerceIn(-NECK_LIMIT, NECK_LIMIT)
        return Pose(body + rel, rel, (-pitch * PITCH_GAIN).coerceIn(-32f, 32f), body)
    }
}
