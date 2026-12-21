//! 3D physics powered by Avian3d, integrated with Lightyear's replication, prediction and rollback.
//!
//! Physics starts paused so 2D minigames and menus pay no simulation cost. A 3D minigame unpauses
//! it with [`unpause_physics`] on `OnEnter(PHASE)` and pauses it again with [`pause_physics`] on
//! `OnExit(PHASE)`.

use avian3d::prelude::*;
use bevy::prelude::*;
use lightyear::avian3d::prelude::LightyearAvianPlugin;

/// Installs Avian3d alongside [`LightyearAvianPlugin`] in its default
/// [`AvianReplicationMode::Position`](lightyear::avian3d::plugin::AvianReplicationMode::Position)
/// mode, with Avian's own transform and interpolation plugins disabled so Lightyear owns `Position`
/// → `Transform` syncing and frame interpolation.
///
/// Must be added after [`NetworkPlugin`](crate::network::NetworkPlugin) so Lightyear's replication
/// registry is ready when physics components are registered.
pub struct PhysicsPlugin;

impl Plugin for PhysicsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PhysicsPlugins::default()
                .build()
                // Lightyear owns Position/Rotation -> Transform syncing and frame interpolation.
                .disable::<PhysicsTransformPlugin>()
                .disable::<PhysicsInterpolationPlugin>(),
            LightyearAvianPlugin::default(),
        ));
        app.world_mut().resource_mut::<Time<Physics>>().pause();
    }
}

/// Pauses Avian3d simulation so 2D minigames and menus don't step physics.
pub fn pause_physics(mut time: ResMut<Time<Physics>>) {
    time.pause();
}

/// Unpauses Avian3d simulation while a 3D minigame is running.
pub fn unpause_physics(mut time: ResMut<Time<Physics>>) {
    time.unpause();
}

#[cfg(test)]
mod tests {
    use avian3d::prelude::*;
    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;

    use super::{PhysicsPlugin, pause_physics, unpause_physics};
    use crate::network::NetworkPlugin;

    #[test]
    fn physics_starts_paused_and_toggles_cleanly() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
            PhysicsPlugin,
        ));
        app.finish();
        app.cleanup();

        assert!(app.world().resource::<Time<Physics>>().is_paused());

        app.world_mut().run_system_once(unpause_physics).unwrap();
        assert!(!app.world().resource::<Time<Physics>>().is_paused());

        app.world_mut().run_system_once(pause_physics).unwrap();
        assert!(app.world().resource::<Time<Physics>>().is_paused());
    }
}
