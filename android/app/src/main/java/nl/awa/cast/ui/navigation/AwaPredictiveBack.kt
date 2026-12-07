package nl.awa.cast.ui.navigation

import android.os.Build
import android.view.RoundedCorner
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.Easing
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.GraphicsLayerScope
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.fastRoundToInt
import androidx.compose.ui.zIndex
import nl.awa.cast.ui.theme.PredictiveBackStyle
import top.yukonga.miuix.kmp.nav.runtime.NavProgrammaticEasing
import top.yukonga.miuix.kmp.nav.transition.NavGesture
import top.yukonga.miuix.kmp.nav.transition.NavMotion
import top.yukonga.miuix.kmp.nav.transition.NavRole
import top.yukonga.miuix.kmp.nav.transition.NavSettle
import top.yukonga.miuix.kmp.nav.transition.NavSettlePhase
import top.yukonga.miuix.kmp.nav.transition.NavSettleSpec
import top.yukonga.miuix.kmp.nav.transition.NavSwipeEdge
import top.yukonga.miuix.kmp.nav.transition.NavTransition
import top.yukonga.miuix.kmp.nav.transition.NavTransitionScope
import top.yukonga.miuix.kmp.nav.transition.NavTransitions
import top.yukonga.miuix.kmp.nav.transition.navDirectionalTransition
import top.yukonga.miuix.kmp.nav.transition.navGraphicsTransition
import kotlin.math.abs
import kotlin.math.exp
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt

// Authentic AOSP / InstallerX-Revived predictive back transitions built on miuix-nav.
// Convention in miuix-nav:
// - scope.relativeDepth <= 0f -> top / outgoing foreground page (0f settled, -1f exited)
// - scope.relativeDepth >  0f -> covered / background page (1f covered, 0f revealed)

private val FastOutExtraSlowIn: Easing = run {
    val knotX = 0.166666f
    val knotY = 0.4f
    val first = CubicBezierEasing(0.05f / knotX, 0f, 0.133333f / knotX, 0.06f / knotY)
    val second = CubicBezierEasing(
        (0.208333f - knotX) / (1f - knotX),
        (0.82f - knotY) / (1f - knotY),
        (0.25f - knotX) / (1f - knotX),
        (1f - knotY) / (1f - knotY),
    )
    Easing { fraction ->
        if (fraction < knotX) {
            knotY * first.transform(fraction / knotX)
        } else {
            knotY + (1f - knotY) * second.transform((fraction - knotX) / (1f - knotX))
        }
    }
}

private val BackGestureEasing: Easing = CubicBezierEasing(0.1f, 0.1f, 0f, 1f)

private fun topProgress(depth: Float): Float = (1f + depth).coerceIn(0f, 1f)
private fun coverProgress(depth: Float): Float = depth.coerceIn(0f, 1f)

private fun snapScaleToPixelExtent(scale: Float, extent: Float): Float =
    if (extent > 0f) (scale * extent).roundToInt() / extent else scale

private fun snapTranslationToPixelEdge(
    translation: Float,
    scale: Float,
    extent: Float,
    pivotFraction: Float = 0.5f,
): Float {
    if (extent <= 0f) return translation
    val scaledEdgeOffset = extent * pivotFraction * (1f - scale)
    return (translation + scaledEdgeOffset).roundToInt() - scaledEdgeOffset
}

private fun shapedTopProgress(progress: Float, gesture: NavGesture?): Float =
    if (gesture == null) progress else 1f - BackGestureEasing.transform((1f - progress).coerceIn(0f, 1f))

@Composable
fun rememberDeviceCornerRadius(defaultRadius: Dp = 32.dp): Dp {
    val view = LocalView.current
    val density = LocalDensity.current
    return remember(view, density, defaultRadius) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val insets = view.rootWindowInsets
            val px = insets?.getRoundedCorner(RoundedCorner.POSITION_TOP_LEFT)?.radius
                ?: insets?.getRoundedCorner(RoundedCorner.POSITION_BOTTOM_LEFT)?.radius
                ?: 0
            if (px > 0) with(density) { px.toDp() } else defaultRadius
        } else {
            defaultRadius
        }
    }
}

fun awaNavTransition(style: PredictiveBackStyle): NavTransition = when (style) {
    PredictiveBackStyle.NONE -> NoPredictiveBackTransition
    PredictiveBackStyle.AOSP -> AospNavTransition
    PredictiveBackStyle.MIUIX -> NavTransitions.MiuixDefault
    PredictiveBackStyle.SCALE -> ScaleNavTransition
    PredictiveBackStyle.CLASSIC -> ClassicNavTransition
}

// --- 1. Authentic Android 14-16 AOSP Cross-Activity Predictive Back ---

private const val BOUNCE_STIFFNESS = 200f
private const val BOUNCE_DAMPING = 0.75f
private const val BOUNCE_MAX_KICK = 1000f
private const val BOUNCE_MIN_KICK = 120f
private const val OPEN_FADE_START = 0.12f
private const val OPEN_FADE_SPAN = 0.71f
private const val CLOSE_FADE_START = 0.21f
private const val CLOSE_FADE_SPAN = 0.74f
private const val CLASSIC_FADE_DURATION = 83f
private const val OPEN_FADE_OFFSET = 50f
private const val CLOSE_FADE_OFFSET = 35f
private const val CROSS_ACTIVITY_MIN_SCALE = 0.9f
private val CrossActivityDrift = 96.dp
private val CrossActivityEdgeMargin = 8.dp

private val ClassicActivityMotion = NavMotion(
    programmatic = NavSettleSpec.Tween(durationMillis = 450, easing = FastOutExtraSlowIn),
)

private val ClassicActivityOpen: NavTransition = navGraphicsTransition(
    motion = ClassicActivityMotion,
    scrim = { 0f },
) { scope ->
    val depth = scope.relativeDepth
    val driftPx = with(scope.density) { CrossActivityDrift.toPx() }
    if (depth <= 0f) {
        val progress = topProgress(depth)
        translationX = (1f - progress) * driftPx
        alpha = if (scope.role == NavRole.Incoming) {
            val settle = scope.settle
            if (settle != null) {
                ((settle.elapsedMillis - OPEN_FADE_OFFSET) / CLASSIC_FADE_DURATION).coerceIn(0f, 1f)
            } else {
                ((progress - OPEN_FADE_START) / OPEN_FADE_SPAN).coerceIn(0f, 1f)
            }
        } else {
            1f
        }
    } else {
        translationX = -coverProgress(depth) * driftPx
    }
}

private val ClassicActivityClose: NavTransition = navGraphicsTransition(
    motion = ClassicActivityMotion,
    scrim = { 0f },
) { scope ->
    val depth = scope.relativeDepth
    val driftPx = with(scope.density) { CrossActivityDrift.toPx() }
    if (depth <= 0f) {
        val progress = topProgress(depth)
        translationX = (1f - progress) * driftPx
        alpha = if (scope.role == NavRole.Outgoing) {
            val settle = scope.settle
            if (settle != null) {
                (1f - (settle.elapsedMillis - CLOSE_FADE_OFFSET) / CLASSIC_FADE_DURATION).coerceIn(0f, 1f)
            } else {
                ((progress - CLOSE_FADE_START) / CLOSE_FADE_SPAN).coerceIn(0f, 1f)
            }
        } else {
            1f
        }
    } else {
        translationX = -coverProgress(depth) * driftPx
    }
}

private val CrossActivityPredictive: NavTransition = navGraphicsTransition(
    opaqueDepth = 1f,
    motion = NavMotion(
        commit = NavSettleSpec.Tween(durationMillis = 450, easing = FastOutExtraSlowIn),
        cancel = NavSettleSpec.Spring(stiffness = 1500f),
    ),
    scrim = { scope ->
        val settle = scope.settle
        val gesture = scope.gesture
        when {
            settle?.phase == NavSettlePhase.Commit ->
                (1f - settle.elapsedMillis / 450f).coerceIn(0f, 1f)
            gesture != null ->
                (scope.relativeDepth.coerceIn(0f, 1f) / (1f - gesture.progress).coerceAtLeast(0.01f)).coerceIn(0f, 1f)
            else -> scope.relativeDepth.coerceIn(0f, 1f)
        }
    },
) { scope ->
    val depth = scope.relativeDepth
    val gesture = scope.gesture
    val settle = scope.settle
    val committing = settle?.phase == NavSettlePhase.Commit
    val widthPx = scope.layoutSize.width.toFloat()
    val heightPx = scope.layoutSize.height.toFloat()
    val driftPx = with(scope.density) { CrossActivityDrift.toPx() }
    val bounce = bounceScale(settle, gesture)
    val hugMax = (
        widthPx * (1f - CROSS_ACTIVITY_MIN_SCALE) / 2f -
            with(scope.density) { CrossActivityEdgeMargin.toPx() }
        ).coerceAtLeast(0f)
    val hugs = gesture?.swipeEdge != NavSwipeEdge.Right
    if (depth <= 0f) {
        val progress = topProgress(depth)
        if (scope.role == NavRole.Outgoing && committing && gesture != null) {
            val releaseProgress = (1f - gesture.progress).coerceAtLeast(0.01f)
            val post = (1f - progress / releaseProgress).coerceIn(0f, 1f)
            val releaseEasedProgress = shapedTopProgress(releaseProgress, gesture)
            val committedScale = CROSS_ACTIVITY_MIN_SCALE + (1f - CROSS_ACTIVITY_MIN_SCALE) * releaseEasedProgress
            val grown = committedScale + (1f - committedScale) * post
            scaleX = snapScaleToPixelExtent(grown * bounce, widthPx)
            scaleY = scaleX
            var tx = if (hugs) (1f - releaseEasedProgress) * hugMax else 0f
            tx += post * driftPx
            alpha = (1f - 5f * (settle.elapsedMillis / 450f)).coerceAtLeast(0f)
            translationX = snapTranslationToPixelEdge(tx, scaleX, widthPx)
            translationY = snapTranslationToPixelEdge(
                translation = crossActivityYShift(gesture, heightPx, scaleX, scope.density),
                scale = scaleY,
                extent = heightPx,
            )
        } else {
            val easedProgress = shapedTopProgress(progress, gesture)
            scaleX = snapScaleToPixelExtent(
                scale = (CROSS_ACTIVITY_MIN_SCALE + (1f - CROSS_ACTIVITY_MIN_SCALE) * easedProgress) * bounce,
                extent = widthPx,
            )
            scaleY = scaleX
            translationX = snapTranslationToPixelEdge(
                translation = if (hugs) (1f - easedProgress) * hugMax else 0f,
                scale = scaleX,
                extent = widthPx,
            )
            alpha = when {
                scope.role == NavRole.Outgoing && gesture != null -> {
                    val releaseProgress = (1f - gesture.progress).coerceAtLeast(0.01f)
                    (1f - (1f - progress / releaseProgress).coerceIn(0f, 1f) * 3.5f).coerceAtLeast(0f)
                }
                gesture != null -> 1f
                else -> (progress / 0.2f).coerceIn(0f, 1f)
            }
            translationY = snapTranslationToPixelEdge(
                translation = crossActivityYShift(gesture, heightPx, scaleX, scope.density),
                scale = scaleX,
                extent = heightPx,
            )
        }
    } else {
        val cover = coverProgress(depth)
        val post = if (gesture != null) {
            val releaseProgress = gesture.progress
            if (releaseProgress >= 1f) 1f
            else (((1f - cover) - releaseProgress) / (1f - releaseProgress)).coerceIn(0f, 1f)
        } else {
            1f - cover
        }
        val rawTranslationX = -(1f - post) * driftPx
        if (gesture != null) {
            val travel = if (committing) gesture.progress else (1f - cover)
            val eased = BackGestureEasing.transform(travel.coerceIn(0f, 1f))
            val liveScale = CROSS_ACTIVITY_MIN_SCALE + (1f - CROSS_ACTIVITY_MIN_SCALE) * (1f - eased)
            scaleX = snapScaleToPixelExtent((liveScale + (1f - liveScale) * post) * bounce, widthPx)
            scaleY = scaleX
        }
        translationX = snapTranslationToPixelEdge(rawTranslationX, scaleX, widthPx)
        translationY = snapTranslationToPixelEdge(
            translation = crossActivityYShift(gesture, heightPx, scaleX, scope.density),
            scale = scaleX,
            extent = heightPx,
        )
    }
}

private val AospNavTransition: NavTransition = navDirectionalTransition(
    push = ClassicActivityOpen,
    pop = ClassicActivityClose,
    predictivePop = CrossActivityPredictive,
)

private fun bounceScale(settle: NavSettle?, gesture: NavGesture?): Float {
    if (settle == null || settle.phase != NavSettlePhase.Commit || gesture == null) return 1f
    val factor = if (gesture.swipeEdge != NavSwipeEdge.None) 2f else 1f
    val floorKick = if (gesture.progress < 0.1f) BOUNCE_MIN_KICK else 0f
    val kick = (abs(settle.releaseVelocity) * 100f * (1f - CROSS_ACTIVITY_MIN_SCALE) * factor)
        .coerceIn(floorKick, BOUNCE_MAX_KICK)
    if (kick <= 0f) return 1f
    val omega = sqrt(BOUNCE_STIFFNESS)
    val omegaD = omega * sqrt(1f - BOUNCE_DAMPING * BOUNCE_DAMPING)
    val t = settle.elapsedMillis / 1000f
    val overlay = -(kick / omegaD) * exp(-BOUNCE_DAMPING * omega * t) * sin(omegaD * t)
    return ((100f + overlay) / 100f).coerceAtMost(1f)
}

private fun crossActivityYShift(gesture: NavGesture?, height: Float, scale: Float, density: Density): Float {
    if (gesture == null || height <= 0f) return 0f
    val rawDelta = gesture.touchY - gesture.initialTouchY
    val half = height / 2f
    val ratio = min(half, abs(rawDelta)) / half
    val damped = 1f - (1f - ratio) * (1f - ratio)
    val marginPx = with(density) { CrossActivityEdgeMargin.toPx() }
    val maxShift = ((height - height * scale) / 2f - marginPx).coerceAtLeast(0f)
    return maxShift * damped * (if (rawDelta < 0f) -1f else 1f)
}

// --- 2. Scale Predictive Back (InstallerX-Revived ScaleNavTransition) ---

private val ScaleExitMotion = NavMotion(
    commit = NavSettleSpec.Tween(durationMillis = 200, easing = FastOutSlowInEasing),
    cancel = NavSettleSpec.Spring(stiffness = 1500f),
    programmatic = NavSettleSpec.Tween(durationMillis = 200, easing = CubicBezierEasing(0.2f, 0f, 0f, 1f)),
)

private val ScalePopTransition: NavTransition = navGraphicsTransition(
    opaqueDepth = 1f,
    motion = ScaleExitMotion,
    scrim = { scope ->
        when {
            scope.settle?.phase == NavSettlePhase.Commit ->
                (1f - (scope.settle?.elapsedMillis ?: 0f) / 200f).coerceIn(0f, 1f)
            scope.gesture != null -> 1f
            else -> coverProgress(scope.relativeDepth)
        }
    },
) { scope ->
    val depth = scope.relativeDepth
    val widthPx = scope.layoutSize.width.toFloat()
    val heightPx = scope.layoutSize.height.toFloat()
    val gesture = scope.gesture
    val sign = if (gesture?.swipeEdge == NavSwipeEdge.Left) 1f else -1f
    val committing = scope.settle?.phase == NavSettlePhase.Commit
    val outgoingCommit = scope.role == NavRole.Outgoing && committing && gesture != null
    if (depth <= 0f) {
        val progress = topProgress(depth)
        val pageScale = if (outgoingCommit) {
            val releaseProgress = (1f - gesture.progress).coerceAtLeast(0.01f)
            val post = (1f - progress / releaseProgress).coerceIn(0f, 1f)
            val releaseEasedProgress = shapedTopProgress(releaseProgress, gesture)
            val committedScale = 0.85f + (1f - 0.85f) * releaseEasedProgress
            committedScale + (0.85f - committedScale) * post
        } else {
            val easedProgress = shapedTopProgress(progress, gesture)
            0.85f + (1f - 0.85f) * easedProgress
        }
        val pivotX = if (gesture?.swipeEdge == NavSwipeEdge.Left) 0.8f else 0.2f
        val pivotY = if (gesture != null && heightPx > 0f) (gesture.touchY / heightPx).coerceIn(0.1f, 0.9f) else 0.5f
        scaleX = snapScaleToPixelExtent(pageScale, widthPx)
        scaleY = scaleX
        transformOrigin = TransformOrigin(pivotFractionX = pivotX, pivotFractionY = pivotY)
        val rawTranslationX = if (gesture != null && scope.settle == null) {
            0f
        } else if (outgoingCommit) {
            val releaseProgress = (1f - gesture.progress).coerceAtLeast(0.01f)
            val post = (1f - progress / releaseProgress).coerceIn(0f, 1f)
            sign * post * widthPx
        } else {
            sign * (1f - progress) * widthPx
        }
        translationX = snapTranslationToPixelEdge(rawTranslationX, scaleX, widthPx, pivotX)
        translationY = snapTranslationToPixelEdge(0f, scaleY, heightPx, pivotY)
    }
}

private val ScaleNavTransition: NavTransition = navDirectionalTransition(
    push = NavTransitions.MiuixDefault,
    pop = ScalePopTransition,
    predictivePop = ScalePopTransition,
)

// --- 3. Classic Predictive Back (InstallerX-Revived ClassicNavTransition) ---

private val ClassicScaleMotion = NavMotion(
    commit = NavSettleSpec.Tween(durationMillis = 200, easing = CubicBezierEasing(0.2f, 0f, 0f, 1f)),
    cancel = NavSettleSpec.Spring(stiffness = 1500f),
    programmatic = NavSettleSpec.Tween(durationMillis = 200, easing = CubicBezierEasing(0.2f, 0f, 0f, 1f)),
)

private val ClassicScalePop: NavTransition = object : NavTransition {
    override val opaqueDepth: Float = 1f
    override val motion: NavMotion = ClassicScaleMotion
    override fun scrimFraction(scope: NavTransitionScope): Float = coverProgress(scope.relativeDepth)
    override fun Modifier.transformEntry(scope: NavTransitionScope): Modifier {
        val z = if (scope.relativeDepth > 0f) 1f else 0f
        return graphicsLayer {
            val depth = scope.relativeDepth
            val widthPx = scope.layoutSize.width.toFloat()
            val heightPx = scope.layoutSize.height.toFloat()
            if (depth <= 0f) {
                val progress = topProgress(depth)
                scaleX = snapScaleToPixelExtent(0.9f + 0.1f * progress, widthPx)
                scaleY = scaleX
                translationX = snapTranslationToPixelEdge(0f, scaleX, widthPx)
                translationY = snapTranslationToPixelEdge(0f, scaleY, heightPx)
                alpha = progress
            } else {
                translationX = snapTranslationToPixelEdge(-coverProgress(depth) * widthPx, 1f, widthPx)
            }
        }.zIndex(z)
    }
}

private val ClassicNavTransition: NavTransition = navDirectionalTransition(
    push = NavTransitions.MiuixDefault,
    pop = ClassicScalePop,
    predictivePop = ClassicScalePop,
)

// --- 4. None (No Predictive Back — keeps page anchored during gesture, plays pop on release) ---

private const val NO_PREDICTIVE_POP_DURATION_MILLIS = 450

private val NoPredictivePop: NavTransition = navGraphicsTransition(
    opaqueDepth = 1f,
    motion = NavMotion(
        commit = NavSettleSpec.Tween(durationMillis = NO_PREDICTIVE_POP_DURATION_MILLIS, easing = NavProgrammaticEasing),
        cancel = NavSettleSpec.Tween(durationMillis = NO_PREDICTIVE_POP_DURATION_MILLIS, easing = NavProgrammaticEasing),
    ),
    scrim = { scope -> 1f - noPredictiveVisualProgress(scope) },
) { scope ->
    applyNoPredictiveTransform(scope, noPredictiveVisualProgress(scope))
}

private val NoPredictiveBackTransition: NavTransition = navDirectionalTransition(
    push = NavTransitions.MiuixDefault,
    pop = NavTransitions.MiuixDefault,
    predictivePop = NoPredictivePop,
)

private fun noPredictiveVisualProgress(scope: NavTransitionScope): Float {
    val gesture = scope.gesture ?: return 0f
    val topDepth = when {
        scope.role == NavRole.Covered -> scope.relativeDepth - 1f
        scope.role == NavRole.Top && scope.settle?.phase == NavSettlePhase.Commit -> scope.relativeDepth - 1f
        else -> scope.relativeDepth
    }
    val totalProgress = -topDepth
    val settle = scope.settle
    return when (settle?.phase) {
        null -> (totalProgress - gesture.progress).coerceIn(0f, 1f)
        NavSettlePhase.Commit -> {
            val settleProgress = NavProgrammaticEasing.transform((settle.elapsedMillis / NO_PREDICTIVE_POP_DURATION_MILLIS).coerceIn(0f, 1f)).coerceIn(0f, 1f)
            val remaining = 1f - settleProgress
            if (remaining <= 0.001f) 1f
            else {
                val anchor = ((totalProgress - settleProgress) / remaining - gesture.progress).coerceIn(0f, 1f)
                anchor + (1f - anchor) * settleProgress
            }
        }
        NavSettlePhase.Cancel -> {
            val settleProgress = NavProgrammaticEasing.transform((settle.elapsedMillis / NO_PREDICTIVE_POP_DURATION_MILLIS).coerceIn(0f, 1f)).coerceIn(0f, 1f)
            val remaining = 1f - settleProgress
            if (remaining <= 0.001f) 0f
            else {
                val anchor = (totalProgress / remaining - gesture.progress).coerceIn(0f, 1f)
                anchor * remaining
            }
        }
        NavSettlePhase.Programmatic -> (totalProgress - gesture.progress).coerceIn(0f, 1f)
    }
}

private fun GraphicsLayerScope.applyNoPredictiveTransform(scope: NavTransitionScope, progress: Float) {
    val widthPx = scope.layoutSize.width.toFloat()
    val direction = if (scope.layoutDirection == LayoutDirection.Rtl) -1f else 1f
    val isLowerEntry = scope.role == NavRole.Covered ||
        (scope.role == NavRole.Top && scope.settle?.phase == NavSettlePhase.Commit)
    if (isLowerEntry) {
        translationX = -direction * (1f - progress) * widthPx * 0.25f
        alpha = 0.9f + 0.1f * progress
    } else {
        translationX = (direction * progress * widthPx).fastRoundToInt().toFloat()
    }
}
