//! What being knocked out looks like through that player's eyes: they fall over, drop their gun and
//! turn to look at who did it, the colours drain away, paint in that player's colour covers the
//! edges of the screen, and a panel says who it was and how long until they're back.
//!
//! A spectator sees the same when the player they watch is knocked out. Only the view falls:
//! [`LookAngles`](crate::LookAngles) and the simulation never notice.

use std::f32::consts::{PI, TAU};

use avian3d::prelude::{SpatialQuery, SpatialQueryFilter};
use bevy::prelude::*;
use bevy::render::view::ColorGrading;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{LocalTimeline, PeerId};

use super::weapons::WeaponsInHand;
use super::{Crosshair, EYE_OFFSET_Y, SATURATION};
use crate::arena::ShooterLayer;
use crate::body::{Health, RespawnAt, Shooter, ShooterKnockedOut};
use crate::config::EYE_HEIGHT;
use crate::round::Scoreboard;
use crate::spectate::{Viewpoint, Watched};
use crate::{PHASE, ShooterInput};
use smocka_shared::camera::GameplayCamera;
use smocka_shared::minigames::impact::{Impact, unfrozen};
use smocka_shared::players::player_color;
use smocka_shared::session::WinningMoment;
use smocka_shared::ui::hud::HUD_SHADOW;
use smocka_shootout::pickups::BuffKind;

/// White, to be tinted.
const SPLAT_IMAGE: &str = "minigames/shooter3d/screen_splat.png";

/// How long it takes to hit the floor, and to bounce once (seconds).
const FALL_TIME: f32 = 0.42;
const BOUNCE_TIME: f32 = 0.26;
/// How far back up the bounce goes, as a share of the fall.
const BOUNCE: f32 = 0.10;
/// How hard the camera shakes on hitting the floor.
const LANDING_SHAKE: f32 = 0.5;
/// How high over the floor the eyes end up (metres), and how far the head tips over (radians).
const EYES_ON_FLOOR: f32 = 0.42;
const TIPPED_OVER: f32 = 20.0_f32.to_radians();
/// The furthest down there could be a floor (metres).
const FLOOR_WITHIN: f32 = 20.0;
/// When the head starts turning towards whoever did it, and how long that takes (seconds).
const TURN_AFTER: f32 = 0.22;
const TURN_TIME: f32 = 0.60;
/// How quickly it follows them from then on (per second).
const FOLLOW: f32 = 7.0;
/// How long the gun takes to drop out of sight (seconds).
const GUN_DROP_TIME: f32 = 0.38;

/// How long the colours take to drain away, and to come back (seconds).
const DRAIN_TIME: f32 = 0.35;
/// How much colour is left then, and how much darker everything is (stops).
const DRAINED_SATURATION: f32 = 0.35;
const DARKER: f32 = 0.7;

/// How long a splat takes to land, and to be wiped off after getting back up (seconds).
const SPLAT_TIME: f32 = 0.16;
const WIPE_TIME: f32 = 0.30;
/// How far splats have run down the screen after a second (percent of their height).
const RUNS_DOWN: f32 = 5.0;
const SPLAT_ALPHA: f32 = 0.94;

/// How long the panel takes to pop up (seconds).
const POP_TIME: f32 = 0.24;
/// How wide the bar is that fills up until getting back up (pixels).
const BAR_WIDTH: f32 = 300.0;
/// How long to wait for word of who did it before looking on the [`Scoreboard`], where it may
/// still say who did it the time before (seconds).
const WAIT_FOR_WORD: f32 = 0.25;

const PANEL_BG: Color = Color::srgba(0.06, 0.07, 0.11, 0.84);
const SOFT_TEXT: Color = Color::srgb(0.80, 0.84, 0.90);

/// The splats on the screen: where their middles are (percent across and down), how big (percent of
/// the screen's shorter side), how far they're turned (radians), and when they land (seconds). They
/// keep to the edges, clear of the panel and of who did it.
const SPLATS: [(Vec2, f32, f32, f32); 9] = [
    (Vec2::new(4.0, 24.0), 74.0, 0.4, 0.00),
    (Vec2::new(97.0, 36.0), 66.0, 2.1, 0.05),
    (Vec2::new(15.0, 95.0), 72.0, 4.0, 0.09),
    (Vec2::new(88.0, 92.0), 84.0, 5.3, 0.03),
    (Vec2::new(23.0, 3.0), 40.0, 1.2, 0.14),
    (Vec2::new(80.0, 2.0), 48.0, 3.3, 0.11),
    (Vec2::new(1.0, 62.0), 42.0, 0.9, 0.17),
    (Vec2::new(51.0, 104.0), 46.0, 2.7, 0.20),
    (Vec2::new(99.0, 65.0), 36.0, 4.6, 0.23),
];

/// Local only: how the player whose eyes this peer sees through is taking their knockout.
#[derive(Resource, Debug, Default)]
pub(super) struct Down {
    /// `None` while they're up.
    fall: Option<Fall>,
    /// The last knockout of that player that this peer heard of, until they're back up.
    heard: Option<ShooterKnockedOut>,
    /// How far the colours have drained away, from 0 to 1.
    drained: f32,
}

/// A player falling over, or lying there.
#[derive(Debug, Clone, Copy)]
struct Fall {
    player: PeerId,
    /// How long ago they were knocked out (seconds).
    time: f32,
    /// How far down their eyes fall (metres).
    height: f32,
    /// How long until they're back up, and how long it was at first (seconds).
    left: f32,
    wait: f32,
    by: Option<By>,
}

/// Who knocked them out, as they were then.
#[derive(Debug, Clone, Copy)]
struct By {
    player: PeerId,
    weapon: Option<BuffKind>,
    /// How far away they were (metres).
    away: f32,
    /// Where they are, or were last seen: what the head turns to.
    place: Vec3,
    /// What they have left.
    health: Health,
}

/// `time` as a share of `whole`, from 0 to 1.
fn share(time: f32, whole: f32) -> f32 {
    (time / whole).clamp(0.0, 1.0)
}

/// The same `share`, but starting and stopping gently.
fn gently(share: f32) -> f32 {
    share * share * (3.0 - 2.0 * share)
}

/// How far down the eyes are `time` seconds into a fall, from 0 to 1.
fn fallen(time: f32) -> f32 {
    let bounce = share(time - FALL_TIME, BOUNCE_TIME);
    share(time, FALL_TIME).powi(2) - BOUNCE * (bounce * PI).sin()
}

/// How big something is that popped up `time` seconds ago: a bit too big before it settles at 1.
fn popped(time: f32, whole: f32) -> f32 {
    let ease = EasingCurve::new(0.4, 1.0, EaseFunction::BackOut);
    ease.sample_clamped(share(time, whole))
}

impl Down {
    /// Whether the player is knocked out.
    pub(super) fn is_down(&self) -> bool {
        self.fall.is_some()
    }

    /// How far the colours have drained away, from 0 to 1.
    pub(super) fn drained(&self) -> f32 {
        self.drained
    }

    /// How far the player's gun has dropped, from 0 to 1, when it's out of sight.
    pub(super) fn gun_dropped(&self) -> f32 {
        self.fall
            .map_or(0.0, |fall| share(fall.time, GUN_DROP_TIME).powi(2))
    }

    /// What the player sees, given what they would if they were still `standing`.
    pub(super) fn view(&self, standing: Transform) -> Transform {
        let Some(fall) = self.fall else {
            return standing;
        };
        let mut view = standing;
        view.translation.y -= fall.height * fallen(fall.time);
        if let Some(by) = fall.by
            && by.place.distance(view.translation) > 0.1
        {
            let turned = view.looking_at(by.place, Vec3::Y).rotation;
            let turning = share(fall.time - TURN_AFTER, TURN_TIME);
            view.rotation = view.rotation.slerp(turned, gently(turning));
        }
        let tipping = 1.0 - (1.0 - share(fall.time, FALL_TIME)).powi(2);
        view.rotate_local_z(TIPPED_OVER * tipping);
        view
    }
}

/// The panel that says what happened, and what's in it.
#[derive(Component)]
struct KnockoutPanel;

#[derive(Component)]
struct KnockoutCard;

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    /// "by Ada", in two parts.
    By,
    Name,
    /// What with, from how far, and how they're doing.
    Details,
    Countdown,
}

/// The part of the bar that's full.
#[derive(Component)]
struct BarFill;

/// A splat on the screen, as in [`SPLATS`].
#[derive(Component)]
struct ScreenSplat(usize);

/// Shows the player whose eyes this peer sees through being knocked out.
pub(super) struct KnockoutPlugin;

impl Plugin for KnockoutPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Down>();
        app.add_systems(OnEnter(PHASE), (get_up, spawn_panel, spawn_splats));
        app.add_observer(hear_of_knockout);
        app.add_systems(
            Update,
            (
                fall_over.run_if(unfrozen),
                (drain_colors, hide_crosshair, show_panel, show_splats),
            )
                .chain()
                .run_if(in_state(PHASE)),
        );
    }
}

fn get_up(mut down: ResMut<Down>) {
    *down = Down::default();
}

fn hear_of_knockout(knockout: On<ShooterKnockedOut>, viewpoint: Viewpoint, mut down: ResMut<Down>) {
    if viewpoint.player() == Some(knockout.victim) {
        down.heard = Some(*knockout.event());
    }
}

/// Every player, and whether it's this peer's own.
type PlayerFate = (
    &'static Shooter,
    &'static Health,
    &'static RespawnAt,
    &'static Transform,
    Has<InputMarker<ShooterInput>>,
);

/// Keep [`Down`] up with the player whose eyes this peer sees through.
#[allow(clippy::too_many_arguments)]
fn fall_over(
    time: Res<Time>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    watched: Res<Watched>,
    players: Query<PlayerFate, Without<GameplayCamera>>,
    boards: Query<&Scoreboard>,
    weapons: WeaponsInHand,
    spatial_query: SpatialQuery,
    mut down: ResMut<Down>,
    mut impact: ResMut<Impact>,
) {
    let dt = time.delta_secs();
    let knocked_out = players
        .iter()
        .find(|(shooter, .., own)| watched.sees_through(shooter, *own))
        .filter(|(_, health, ..)| !health.is_alive());
    let draining = if knocked_out.is_some() { dt } else { -dt };
    if knocked_out.is_some() || down.drained > 0.0 {
        down.drained = (down.drained + draining / DRAIN_TIME).clamp(0.0, 1.0);
    }
    let Some((shooter, _, respawn_at, body, _)) = knocked_out else {
        // Word of a knockout may be here before the health that goes with it, so keep that.
        if down.fall.is_some() {
            down.fall = None;
            down.heard = None;
        }
        return;
    };

    let eyes = body.translation + Vec3::Y * EYE_OFFSET_Y;
    let mut fall = down
        .fall
        .filter(|fall| fall.player == shooter.owner)
        .unwrap_or_else(|| {
            let arena = SpatialQueryFilter::from_mask(ShooterLayer::Arena);
            let floor = spatial_query
                .cast_ray(eyes, Dir3::NEG_Y, FLOOR_WITHIN, true, &arena)
                .map_or(EYE_HEIGHT, |hit| hit.distance);
            Fall {
                player: shooter.owner,
                time: 0.0,
                height: (floor - EYES_ON_FLOOR).max(0.0),
                left: 0.0,
                wait: 0.0,
                by: None,
            }
        });
    let before = fall.time;
    fall.time += dt;
    if before < FALL_TIME && fall.time >= FALL_TIME {
        impact.shake(LANDING_SHAKE);
    }
    fall.left = respawn_at.0.map_or(0.0, |at| {
        (at - timeline.tick()).max(0) as f32 * fixed.timestep().as_secs_f32()
    });
    fall.wait = fall.wait.max(fall.left);

    let heard = down
        .heard
        .filter(|knockout| knockout.victim == fall.player)
        .map(|knockout| knockout.shooter);
    let on_board = || {
        let board = boards.iter().next()?;
        board.entry(fall.player)?.knocked_out_by
    };
    let by = fall
        .by
        .map(|by| by.player)
        .or(heard)
        .or_else(|| (fall.time >= WAIT_FOR_WORD).then(on_board).flatten());
    let found = by.and_then(|by| players.iter().find(|(other, ..)| other.owner == by));
    if let Some((other, health, _, place, _)) = found {
        let place = place.translation;
        let by = fall.by.get_or_insert_with(|| By {
            player: other.owner,
            weapon: weapons.of(Some(other.owner)).map(|(weapon, _)| weapon),
            away: place.distance(body.translation),
            place,
            health: *health,
        });
        by.health = *health;
        by.place.smooth_nudge(&place, FOLLOW, dt);
    }
    down.fall = Some(fall);
}

fn drain_colors(down: Res<Down>, mut cameras: Query<&mut ColorGrading, With<GameplayCamera>>) {
    if !down.is_changed() {
        return;
    }
    let drained = gently(down.drained());
    for mut grading in &mut cameras {
        grading.global.post_saturation = SATURATION.lerp(DRAINED_SATURATION, drained);
        grading.global.exposure = -DARKER * drained;
    }
}

fn hide_crosshair(down: Res<Down>, mut crosshairs: Query<&mut Visibility, With<Crosshair>>) {
    for mut visibility in &mut crosshairs {
        visibility.set_if_neq(if down.is_down() {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
}

fn spawn_panel(mut commands: Commands) {
    let text = |line: Line, size: f32, color: Color| {
        (
            line,
            Text::default(),
            TextFont::from_font_size(size),
            TextColor(color),
            HUD_SHADOW,
        )
    };
    commands.spawn((
        KnockoutPanel,
        Pickable::IGNORE,
        Visibility::Hidden,
        Node {
            position_type: PositionType::Absolute,
            // Over the middle, where whoever did it is.
            top: percent(15.0),
            width: percent(100.0),
            justify_content: JustifyContent::Center,
            ..default()
        },
        DespawnOnExit(PHASE),
        children![(
            KnockoutCard,
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: px(4.0),
                padding: UiRect::axes(px(34.0), px(16.0)),
                border: UiRect::all(px(3.0)),
                border_radius: BorderRadius::all(px(14.0)),
                ..default()
            },
            UiTransform::default(),
            BackgroundColor(PANEL_BG),
            BorderColor::all(Color::WHITE),
            children![
                (
                    Text::new("KNOCKED OUT"),
                    TextFont::from_font_size(46.0),
                    TextColor(Color::WHITE),
                    HUD_SHADOW,
                ),
                (
                    Node {
                        column_gap: px(9.0),
                        align_items: AlignItems::Baseline,
                        ..default()
                    },
                    children![
                        text(Line::By, 22.0, SOFT_TEXT),
                        text(Line::Name, 32.0, Color::WHITE),
                    ],
                ),
                text(Line::Details, 18.0, SOFT_TEXT),
                (
                    Node {
                        width: px(BAR_WIDTH),
                        height: px(10.0),
                        margin: UiRect::top(px(10.0)),
                        border_radius: BorderRadius::all(px(5.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.16)),
                    children![(
                        BarFill,
                        Node {
                            width: percent(0.0),
                            height: percent(100.0),
                            border_radius: BorderRadius::all(px(5.0)),
                            ..default()
                        },
                        BackgroundColor(Color::WHITE),
                    )],
                ),
                text(Line::Countdown, 20.0, Color::WHITE),
            ],
        )],
    ));
}

/// "Rapid fire · 14 m away · 1 of 4 health left".
fn details(by: &By) -> String {
    let weapon = by.weapon.map(|weapon| weapon.name().to_owned());
    let away = format!("{:.0} m away", by.away);
    let health = match by.health {
        health if !health.is_alive() => "knocked out too".to_owned(),
        Health { remaining, max } if remaining == max => "not a scratch".to_owned(),
        Health { remaining, max } => format!("{remaining} of {max} health left"),
    };
    let known: Vec<String> = weapon.into_iter().chain([away, health]).collect();
    known.join(" · ")
}

type CardLook<'w, 's> = Single<
    'w,
    's,
    (&'static mut UiTransform, &'static mut BorderColor),
    (With<KnockoutCard>, Without<BarFill>),
>;

/// Say who did it and how long until they're back, unless the round has just been won: that has the
/// screen to itself.
fn show_panel(
    down: Res<Down>,
    boards: Query<&Scoreboard>,
    winning: Query<&WinningMoment>,
    mut panel: Single<&mut Visibility, With<KnockoutPanel>>,
    card: CardLook,
    fill: Single<(&mut Node, &mut BackgroundColor), With<BarFill>>,
    mut lines: Query<(&Line, &mut Text, &mut TextColor)>,
) {
    let won = winning.iter().any(|moment| moment.0);
    let Some(fall) = down.fall.filter(|_| !won) else {
        panel.set_if_neq(Visibility::Hidden);
        return;
    };
    panel.set_if_neq(Visibility::Inherited);
    let entry = fall
        .by
        .and_then(|by| boards.iter().next()?.entry(by.player));
    let color = entry.map_or(Color::WHITE, |entry| player_color(entry.color));

    let (mut transform, mut border) = card.into_inner();
    transform.scale = Vec2::splat(popped(fall.time, POP_TIME));
    border.set_if_neq(BorderColor::all(color));
    let (mut bar, mut bar_color) = fill.into_inner();
    let waited = 1.0 - share(fall.left, fall.wait.max(f32::EPSILON));
    bar.width = percent(100.0 * waited);
    bar_color.set_if_neq(BackgroundColor(color));

    for (line, mut text, mut text_color) in &mut lines {
        let words = match line {
            Line::By => entry.map_or(String::new(), |_| "by".into()),
            Line::Name => entry.map_or(String::new(), |entry| entry.name.clone()),
            Line::Details => fall.by.as_ref().map_or(String::new(), details),
            Line::Countdown => format!("Back in {:.1} s", fall.left),
        };
        text.set_if_neq(Text(words));
        if *line == Line::Name {
            text_color.set_if_neq(TextColor(color));
        }
    }
}

fn spawn_splats(mut commands: Commands, assets: Option<Res<AssetServer>>) {
    let image: Handle<Image> = assets.map_or_else(default, |assets| assets.load(SPLAT_IMAGE));
    for (index, (at, size, turn, _)) in SPLATS.into_iter().enumerate() {
        commands.spawn((
            ScreenSplat(index),
            // Under the HUD, which has to stay readable.
            GlobalZIndex(-1),
            Pickable::IGNORE,
            Visibility::Hidden,
            ImageNode {
                color: Color::NONE,
                image: image.clone(),
                ..default()
            },
            Node {
                position_type: PositionType::Absolute,
                left: percent(at.x),
                top: percent(at.y),
                width: vmin(size),
                height: vmin(size),
                ..default()
            },
            UiTransform {
                translation: Val2::percent(-50.0, -50.0),
                rotation: Rot2::radians(turn % TAU),
                ..default()
            },
            DespawnOnExit(PHASE),
        ));
    }
}

/// Splat the screen's edges with the paint of whoever did it, which runs down a little, and wipe it
/// off once back up.
fn show_splats(
    time: Res<Time>,
    down: Res<Down>,
    boards: Query<&Scoreboard>,
    mut splats: Query<(
        &ScreenSplat,
        &mut ImageNode,
        &mut UiTransform,
        &mut Visibility,
    )>,
) {
    let paint = down.fall.and_then(|fall| {
        let entry = boards.iter().next()?.entry(fall.by?.player)?;
        Some((fall.time, player_color(entry.color)))
    });
    for (splat, mut image, mut transform, mut visibility) in &mut splats {
        let (.., lands) = SPLATS[splat.0];
        let alpha = match paint {
            Some((time, color)) if time >= lands => {
                image.color = color.with_alpha(SPLAT_ALPHA);
                transform.scale = Vec2::splat(popped(time - lands, SPLAT_TIME));
                let down = RUNS_DOWN * (time - lands);
                transform.translation = Val2::percent(-50.0, down - 50.0);
                SPLAT_ALPHA
            }
            Some(_) => 0.0,
            None => {
                let left = image.color.alpha() - SPLAT_ALPHA * time.delta_secs() / WIPE_TIME;
                left.max(0.0)
            }
        };
        if *visibility != Visibility::Hidden || alpha > 0.0 {
            image.color.set_alpha(alpha);
        }
        visibility.set_if_neq(if alpha > 0.0 {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

#[cfg(test)]
mod tests {
    use avian3d::prelude::{Physics, PhysicsTime};
    use bevy::prelude::*;
    use lightyear::prelude::{LocalTimeline, PeerId, Tick};

    use super::{
        By, Down, EYES_ON_FLOOR, FALL_TIME, Fall, KnockoutPanel, Line, TURN_AFTER, TURN_TIME,
        details, fall_over, fallen, hear_of_knockout, show_panel, spawn_panel,
    };
    use crate::arena::{COURTYARD, spawn_layout_colliders};
    use crate::body::{Health, RespawnAt, Shooter, ShooterKnockedOut, body_center_from_feet};
    use crate::config::{EYE_HEIGHT, MAX_HEALTH};
    use crate::round::{ScoreEntry, Scoreboard};
    use crate::spectate::Watched;
    use smocka_shared::minigames::impact::Impact;
    use smocka_shared::network::NetworkPlugin;
    use smocka_shared::physics::PhysicsPlugin;
    use smocka_shared::session::WinningMoment;
    use smocka_shootout::pickups::BuffKind;

    const ADA: PeerId = PeerId::Netcode(1);
    const BO: PeerId = PeerId::Netcode(2);
    const CY: PeerId = PeerId::Netcode(3);

    fn by(player: PeerId, place: Vec3) -> By {
        By {
            player,
            weapon: None,
            away: 14.2,
            place,
            health: Health::full(MAX_HEALTH),
        }
    }

    fn fall(time: f32, by: Option<By>) -> Fall {
        Fall {
            player: ADA,
            time,
            height: 1.1,
            left: 0.5,
            wait: 2.0,
            by,
        }
    }

    fn board(knocked_ada_out: PeerId) -> Scoreboard {
        let entry = |player, name: &str, knocked_out_by| ScoreEntry {
            player,
            name: name.into(),
            color: 0,
            team: None,
            knockouts: 0,
            deaths: 0,
            knocked_out_by,
        };
        Scoreboard {
            entries: vec![
                entry(ADA, "Ada", Some(knocked_ada_out)),
                entry(BO, "Bo", None),
                entry(CY, "Cy", None),
            ],
            ..default()
        }
    }

    #[test]
    fn a_fall_ends_on_the_floor_and_never_goes_through_it() {
        assert_eq!(fallen(0.0), 0.0);
        assert!((fallen(FALL_TIME) - 1.0).abs() < 1e-5);
        assert!((fallen(5.0) - 1.0).abs() < 1e-5);
        for step in 0..100 {
            let down = fallen(step as f32 * 0.02);
            assert!((0.0..=1.0 + 1e-5).contains(&down), "{down}");
        }
    }

    #[test]
    fn a_knocked_out_player_ends_up_looking_at_whoever_did_it() {
        let standing = Transform::from_xyz(3.0, 1.55, 2.0).looking_to(Vec3::X, Vec3::Y);
        let mut down = Down::default();
        assert_eq!(down.view(standing), standing);

        let place = Vec3::new(-8.0, 0.9, 10.0);
        down.fall = Some(fall(0.0, Some(by(BO, place))));
        let first = down.view(standing);
        assert!(first.translation.distance(standing.translation) < 1e-4);
        assert!(first.rotation.angle_between(standing.rotation) < 1e-3);

        down.fall = Some(fall(TURN_AFTER + TURN_TIME, Some(by(BO, place))));
        let last = down.view(standing);
        assert!((standing.translation.y - last.translation.y - 1.1).abs() < 0.12);
        let toward = (place - last.translation).normalize();
        assert!(last.forward().dot(toward) > 0.999);
        assert!(last.up().y < 0.99, "tipped over");
    }

    #[test]
    fn it_names_who_did_it_this_time_even_if_the_scoreboard_is_late() {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            bevy::state::app::StatesPlugin,
            NetworkPlugin,
            PhysicsPlugin,
        ));
        app.finish();
        app.cleanup();
        let world = app.world_mut();
        world.resource_mut::<Time<Physics>>().unpause();
        spawn_layout_colliders(&mut world.commands(), &COURTYARD);
        app.update();
        let world = app.world_mut();
        world.run_schedule(FixedPostUpdate);
        world.init_resource::<LocalTimeline>();
        world.init_resource::<Down>();
        world.init_resource::<Impact>();
        world.insert_resource(Watched(Some(ADA)));
        world.add_observer(hear_of_knockout);
        // The time before, it was Cy.
        world.spawn(board(CY));
        let mut spawn = |owner: PeerId, feet: Vec3| {
            let shooter = Shooter {
                owner,
                name: String::new(),
                color: 0,
                team: None,
            };
            let place = Transform::from_translation(body_center_from_feet(feet));
            let health = Health::full(MAX_HEALTH);
            world.spawn((shooter, health, RespawnAt(None), place)).id()
        };
        let ada = spawn(ADA, Vec3::new(-4.0, 0.0, 0.0));
        spawn(BO, Vec3::new(-4.0, 0.0, -6.0));
        spawn(CY, Vec3::new(5.0, 0.0, 0.0));

        world.run_system_cached(fall_over).unwrap();
        assert!(!world.resource::<Down>().is_down());

        world.get_mut::<Health>(ada).unwrap().remaining = 0;
        world.get_mut::<RespawnAt>(ada).unwrap().0 = Some(Tick(100));
        world.run_system_cached(fall_over).unwrap();
        let down = world.resource::<Down>().fall.unwrap();
        assert!(down.by.is_none(), "not Cy again");
        assert!((down.height - (EYE_HEIGHT - EYES_ON_FLOOR)).abs() < 0.02);
        assert!(down.left > 0.0);

        world.trigger(ShooterKnockedOut {
            victim: ADA,
            shooter: BO,
        });
        world.run_system_cached(fall_over).unwrap();
        let by = world.resource::<Down>().fall.unwrap().by.unwrap();
        assert_eq!(by.player, BO);
        assert!((by.away - 6.0).abs() < 1e-3);

        world.get_mut::<Health>(ada).unwrap().remaining = MAX_HEALTH;
        world.run_system_cached(fall_over).unwrap();
        let down = world.resource::<Down>();
        assert!(!down.is_down());
        assert!(down.heard.is_none());
    }

    #[test]
    fn details_say_what_with_from_how_far_and_how_they_are_doing() {
        let mut by = by(BO, Vec3::ZERO);
        assert_eq!(details(&by), "14 m away · not a scratch");
        by.weapon = Some(BuffKind::RapidFire);
        by.health.remaining = 1;
        assert_eq!(
            details(&by),
            format!("Rapid fire · 14 m away · 1 of {MAX_HEALTH} health left")
        );
        by.health.remaining = 0;
        assert!(details(&by).ends_with("knocked out too"));
    }

    #[test]
    fn the_panel_is_only_there_while_down_and_gives_way_to_a_win() {
        let mut world = World::new();
        world.init_resource::<Down>();
        world.spawn(board(BO));
        world.run_system_cached(spawn_panel).unwrap();
        let shown = |world: &mut World| {
            world.run_system_cached(show_panel).unwrap();
            let mut panels = world.query_filtered::<&Visibility, With<KnockoutPanel>>();
            *panels.single(world).unwrap() != Visibility::Hidden
        };
        assert!(!shown(&mut world));

        world.resource_mut::<Down>().fall = Some(fall(1.0, Some(by(BO, Vec3::ZERO))));
        assert!(shown(&mut world));
        let mut lines = world.query::<(&Line, &Text)>();
        let mut line = |wanted: Line| {
            let mut found = lines.iter(&world).filter(|(line, _)| **line == wanted);
            found.next().unwrap().1.0.clone()
        };
        assert_eq!([line(Line::By), line(Line::Name)], ["by", "Bo"]);
        assert_eq!(line(Line::Countdown), "Back in 0.5 s");

        world.spawn(WinningMoment(true));
        assert!(!shown(&mut world));
    }
}
