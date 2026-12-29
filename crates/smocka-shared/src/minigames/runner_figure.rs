//! The arms and legs of `minigames/dodge/runner.glb`, the figure players run about as in Dodge and
//! Obstacle Course, for whoever wants to move them.

use bevy::prelude::*;
use bevy::world_serialization::WorldInstanceReady;

/// Where the limbs are attached in `runner.glb`'s own space (`+X` forward, `+Y` up, its middle at
/// the origin).
pub const LEFT_HIP: Vec3 = Vec3::new(0.0, -0.20, 0.17);
pub const RIGHT_HIP: Vec3 = Vec3::new(0.0, -0.20, -0.17);
pub const LEFT_SHOULDER: Vec3 = Vec3::new(0.0, 0.17, 0.36);
pub const RIGHT_SHOULDER: Vec3 = Vec3::new(0.0, 0.17, -0.36);

/// Goes on an entity `runner.glb` is spawned on, for it to get its [`RunnerLimbs`].
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct RunnerFigure;

/// The nodes that make up each limb of a [`RunnerFigure`], once its scene has spawned. All of them
/// start out with an identity [`Transform`].
#[derive(Component, Debug, Clone, Default)]
pub struct RunnerLimbs {
    pub left_leg: Vec<Entity>,
    pub right_leg: Vec<Entity>,
    pub left_arm: Vec<Entity>,
    pub right_arm: Vec<Entity>,
}

impl RunnerLimbs {
    /// The left and right leg and the left and right arm, each with where it's attached.
    pub fn with_pivots(&self) -> [(Vec3, &[Entity]); 4] {
        [
            (LEFT_HIP, &self.left_leg),
            (RIGHT_HIP, &self.right_leg),
            (LEFT_SHOULDER, &self.left_arm),
            (RIGHT_SHOULDER, &self.right_arm),
        ]
    }
}

/// The transform that turns something by `rotation` around `pivot`, in the space both are in.
pub fn rotate_around(pivot: Vec3, rotation: Quat) -> Transform {
    Transform {
        translation: pivot - rotation * pivot,
        rotation,
        scale: Vec3::ONE,
    }
}

/// Finds the limbs of every [`RunnerFigure`].
pub struct RunnerFigurePlugin;

impl Plugin for RunnerFigurePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(collect_limbs);
    }
}

fn collect_limbs(
    trigger: On<WorldInstanceReady>,
    figures: Query<(), With<RunnerFigure>>,
    children: Query<&Children>,
    names: Query<&Name>,
    mut commands: Commands,
) {
    if !figures.contains(trigger.entity) {
        return;
    }
    let mut limbs = RunnerLimbs::default();
    let mut stack = vec![trigger.entity];
    while let Some(entity) = stack.pop() {
        if let Ok(name) = names.get(entity) {
            match name.as_str() {
                "LegL" | "BootL" => limbs.left_leg.push(entity),
                "LegR" | "BootR" => limbs.right_leg.push(entity),
                "UpperArm_-1.0" | "Elbow_-1.0" | "Forearm_-1.0" | "Glove_-1.0" => {
                    limbs.left_arm.push(entity);
                }
                "UpperArm_1.0" | "Elbow_1.0" | "Forearm_1.0" | "Glove_1.0" => {
                    limbs.right_arm.push(entity);
                }
                _ => {}
            }
        }
        if let Ok(kids) = children.get(entity) {
            stack.extend(kids.iter());
        }
    }
    commands.entity(trigger.entity).insert(limbs);
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use super::{LEFT_HIP, rotate_around};

    #[test]
    fn rotate_around_keeps_pivot_fixed_and_swings_foot_forward() {
        let tf = rotate_around(LEFT_HIP, Quat::from_rotation_z(0.6));
        assert!(tf.transform_point(LEFT_HIP).distance(LEFT_HIP) < 1e-5);

        let boot = Vec3::new(0.0, -0.64, 0.17);
        let swung = tf.transform_point(boot);
        assert!(
            swung.x > 0.2,
            "positive Z rotation should swing foot forward (+X): {swung}"
        );
        assert!(swung.y > boot.y, "swung foot should lift slightly: {swung}");
    }
}
