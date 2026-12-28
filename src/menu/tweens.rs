//! Lightweight UI entrance and pop tweens driven by Bevy's built-in [`EaseFunction`].
//!
//! Uses [`Time<Real>`] so menu and HUD animations stay smooth even during gameplay hit-stop
//! freezes. Each tween removes itself once it reaches its target value.

use bevy::prelude::*;

/// Animates a UI node's [`UiTransform::scale`] from `from` to `to` over `duration` seconds after
/// an optional `delay`.
#[derive(Component, Debug, Clone, Copy)]
#[require(UiTransform)]
pub struct UiScaleTween {
    pub from: f32,
    pub to: f32,
    pub elapsed: f32,
    pub duration: f32,
    pub delay: f32,
    pub ease: EaseFunction,
}

impl UiScaleTween {
    /// Pop a UI element in from `from` scale to `1.0` with a gentle overshoot.
    pub fn pop_in(from: f32, duration: f32, delay: f32) -> Self {
        Self {
            from,
            to: 1.0,
            elapsed: 0.0,
            duration: duration.max(f32::EPSILON),
            delay: delay.max(0.0),
            ease: EaseFunction::BackOut,
        }
    }

    /// Evaluate the current scale value.
    pub fn value(&self) -> f32 {
        let active = (self.elapsed - self.delay).max(0.0);
        let t = (active / self.duration).clamp(0.0, 1.0);
        EasingCurve::new(self.from, self.to, self.ease).sample_clamped(t)
    }

    /// Whether the tween has reached its end.
    pub fn is_done(&self) -> bool {
        self.elapsed >= self.delay + self.duration
    }
}

/// Animates a UI node's [`UiTransform::translation`] (in logical pixels) from `from` to `to` over
/// `duration` seconds after an optional `delay`.
#[derive(Component, Debug, Clone, Copy)]
#[require(UiTransform)]
pub struct UiSlideTween {
    pub from: Vec2,
    pub to: Vec2,
    pub elapsed: f32,
    pub duration: f32,
    pub delay: f32,
    pub ease: EaseFunction,
}

impl UiSlideTween {
    /// Slide a UI element into its resting position (`Vec2::ZERO`) from `offset` pixels away.
    pub fn slide_in(offset: Vec2, duration: f32, delay: f32) -> Self {
        Self {
            from: offset,
            to: Vec2::ZERO,
            elapsed: 0.0,
            duration: duration.max(f32::EPSILON),
            delay: delay.max(0.0),
            ease: EaseFunction::CubicOut,
        }
    }

    /// Evaluate the current pixel offset.
    pub fn value(&self) -> Vec2 {
        let active = (self.elapsed - self.delay).max(0.0);
        let t = (active / self.duration).clamp(0.0, 1.0);
        EasingCurve::new(self.from, self.to, self.ease).sample_clamped(t)
    }

    /// Whether the tween has reached its end.
    pub fn is_done(&self) -> bool {
        self.elapsed >= self.delay + self.duration
    }
}

/// Advances [`UiScaleTween`] and [`UiSlideTween`] components every frame.
pub struct UiTweensPlugin;

impl Plugin for UiTweensPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (tick_scale_tweens, tick_slide_tweens));
    }
}

fn tick_scale_tweens(
    time: Option<Res<Time<Real>>>,
    mut tweens: Query<(Entity, &mut UiScaleTween, &mut UiTransform)>,
    mut commands: Commands,
) {
    let dt = time.map_or(0.0, |t| t.delta_secs());
    for (entity, mut tween, mut transform) in &mut tweens {
        tween.elapsed += dt;
        if tween.is_done() {
            transform.scale = Vec2::splat(tween.to);
            commands.entity(entity).remove::<UiScaleTween>();
        } else {
            transform.scale = Vec2::splat(tween.value());
        }
    }
}

fn tick_slide_tweens(
    time: Option<Res<Time<Real>>>,
    mut tweens: Query<(Entity, &mut UiSlideTween, &mut UiTransform)>,
    mut commands: Commands,
) {
    let dt = time.map_or(0.0, |t| t.delta_secs());
    for (entity, mut tween, mut transform) in &mut tweens {
        tween.elapsed += dt;
        if tween.is_done() {
            transform.translation = Val2::px(tween.to.x, tween.to.y);
            commands.entity(entity).remove::<UiSlideTween>();
        } else {
            let offset = tween.value();
            transform.translation = Val2::px(offset.x, offset.y);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::prelude::*;

    use super::{UiScaleTween, UiSlideTween, UiTweensPlugin};

    #[test]
    fn scale_tween_respects_delay_and_removes_itself_when_done() {
        let mut app = App::new();
        app.init_resource::<Time<Real>>();
        app.add_plugins(UiTweensPlugin);

        let entity = app
            .world_mut()
            .spawn(UiScaleTween::pop_in(0.5, 0.2, 0.1))
            .id();

        // Still in delay window: holds initial scale.
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_secs_f32(0.05));
        app.update();
        let scale = app.world().get::<UiTransform>(entity).unwrap().scale;
        assert!((scale.x - 0.5).abs() < 1e-4, "{scale:?}");

        // Mid-tween: has progressed beyond starting scale.
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_secs_f32(0.15));
        app.update();
        let scale = app.world().get::<UiTransform>(entity).unwrap().scale;
        assert!(scale.x > 0.6, "{scale:?}");

        // Past end: snaps to 1.0 and removes component.
        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_secs_f32(0.20));
        app.update();
        let scale = app.world().get::<UiTransform>(entity).unwrap().scale;
        assert!((scale.x - 1.0).abs() < 1e-4, "{scale:?}");
        assert!(app.world().get::<UiScaleTween>(entity).is_none());
    }

    #[test]
    fn slide_tween_settles_at_origin_and_removes_itself() {
        let mut app = App::new();
        app.init_resource::<Time<Real>>();
        app.add_plugins(UiTweensPlugin);

        let entity = app
            .world_mut()
            .spawn(UiSlideTween::slide_in(Vec2::new(0.0, 20.0), 0.2, 0.0))
            .id();

        app.world_mut()
            .resource_mut::<Time<Real>>()
            .advance_by(Duration::from_secs_f32(0.25));
        app.update();
        let translation = app.world().get::<UiTransform>(entity).unwrap().translation;
        assert_eq!(translation, Val2::px(0.0, 0.0));
        assert!(app.world().get::<UiSlideTween>(entity).is_none());
    }
}
