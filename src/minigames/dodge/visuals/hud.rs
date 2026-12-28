//! Dodge's HUD: the clock and how many are left at the top, this player's hearts in the corner (or
//! how to fire their cannon), a name and hearts over every dodger, and a name over every crewed
//! cannon.

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::input::native::InputMarker;
use lightyear::prelude::{Client, Connected, LocalId, LocalTimeline};

use super::cannoneer_visuals::Rider;
use super::{CAMERA_EYE, DodgerVisual};
use crate::camera::GameplayCamera;
use crate::controls::{ControlAction, Controls, Verb};
use crate::minigames::Minigame;
use crate::minigames::countdown::StartTick;
use crate::minigames::dodge::PHASE;
use crate::minigames::dodge::cannoneer::Cannoneer;
use crate::minigames::dodge::config::PLAYER_HEIGHT;
use crate::minigames::dodge::dodge_input::DodgeInput;
use crate::minigames::dodge::dodger::{Dodger, DodgerKnockedOut, Hearts};
use crate::minigames::dodge::round::{EndTick, clock};
use crate::players::{local_peer_id, player_color};
use crate::ui::hud::{HUD_BOTTOM_SAFE, HUD_PANEL_BG, HUD_PANEL_RADIUS};

pub(super) const HEART_IMAGE: &str = "minigames/dodge/heart.png";

const TAG_BACKGROUND: Color = Color::srgba(0.06, 0.07, 0.13, 0.60);
const LATE_COLOR: Color = Color::srgb(1.0, 0.42, 0.36);
/// Tints for the hearts someone has, and for those they've lost.
pub(super) const HEART_COLOR: Color = Color::srgb(1.0, 0.30, 0.38);
const LOST_HEART_COLOR: Color = Color::srgba(0.55, 0.57, 0.68, 0.45);

/// The clock turns red with this many seconds left.
const LATE_SECONDS: u32 = 15;
/// How far above its feet a dodger's tag is, in metres.
const TAG_HEIGHT: f32 = PLAYER_HEIGHT + 0.45;
/// The space a tag is centred in, in pixels.
const TAG_WIDTH: f32 = 180.0;

#[derive(Component)]
struct ClockText;

#[derive(Component)]
struct StandingText;

/// This player's hearts, or what they're doing without any.
#[derive(Component)]
struct OwnPanel;

/// The name, and hearts if there are any, over a dodger or a cannoneer.
#[derive(Component)]
struct Tag {
    over: Entity,
}

/// On a dodger or a cannoneer that has its [`Tag`].
#[derive(Component)]
struct Tagged;

/// Heart number `index` of a dodger, in its tag or in [`OwnPanel`].
#[derive(Component)]
struct HeartIcon {
    dodger: Entity,
    index: u32,
}

/// Shows the HUD.
pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_observer(tell_own_player_they_are_out);
        app.add_systems(
            Update,
            (
                update_clock,
                attach_tags,
                attach_cannoneer_tags,
                show_own_hearts,
                show_own_cannon,
                show_watching,
                color_hearts,
            )
                .run_if(in_state(PHASE)),
        );
        app.add_systems(
            PostUpdate,
            move_tags
                .after(TransformSystems::Propagate)
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_hud(mut commands: Commands) {
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: px(14),
            width: percent(100),
            justify_content: JustifyContent::Center,
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            Node {
                column_gap: px(18),
                align_items: AlignItems::Center,
                padding: UiRect::axes(px(18), px(7)),
                border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
                ..default()
            },
            BackgroundColor(HUD_PANEL_BG),
            children![
                (
                    ClockText,
                    Text::default(),
                    TextFont::from_font_size(24.0),
                    TextColor(Color::WHITE),
                ),
                (
                    StandingText,
                    Text::default(),
                    TextFont::from_font_size(18.0),
                    TextColor(Color::srgb(0.80, 0.85, 1.0)),
                ),
            ],
        )],
    ));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            // In the corner over "Esc: menu", clear of the arena.
            left: px(14),
            bottom: px(HUD_BOTTOM_SAFE),
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            OwnPanel,
            Node {
                column_gap: px(8),
                align_items: AlignItems::Center,
                padding: UiRect::axes(px(14), px(8)),
                border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
                ..default()
            },
            BackgroundColor(HUD_PANEL_BG),
            Visibility::Hidden,
        )],
    ));
}

/// Show the time left, and how many dodgers are.
fn update_clock(
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    round: Option<Single<(&StartTick, &EndTick)>>,
    dodgers: Query<&Hearts, With<Dodger>>,
    time_text: Single<(&mut Text, &mut TextColor), With<ClockText>>,
    standing_text: Single<&mut Text, (With<StandingText>, Without<ClockText>)>,
) {
    let Some(round) = round else {
        return;
    };
    let (start, end) = *round;
    let left = end.seconds_left(*start, timeline.tick(), fixed.timestep());
    let (mut text, mut color) = time_text.into_inner();
    text.set_if_neq(Text::new(clock(left)));
    color.set_if_neq(TextColor(if left <= LATE_SECONDS {
        LATE_COLOR
    } else {
        Color::WHITE
    }));
    let standing = dodgers.iter().filter(|hearts| hearts.left > 0).count();
    standing_text
        .into_inner()
        .set_if_neq(Text::new(format!("{standing} standing")));
}

/// `max` hearts for `dodger`, each `size` pixels wide.
fn heart_icons(
    parent: &mut ChildSpawnerCommands,
    image: &Handle<Image>,
    dodger: Entity,
    max: u32,
    size: f32,
) {
    for index in 0..max {
        parent.spawn((
            HeartIcon { dodger, index },
            ImageNode::new(image.clone()).with_color(HEART_COLOR),
            Node {
                width: px(size),
                height: px(size),
                ..default()
            },
            Pickable::IGNORE,
        ));
    }
}

/// Dodgers with a figure to put a tag over. Other players' positions arrive a moment after their
/// names, and they have no figure until then.
type NewDodgers<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Dodger, &'static Hearts),
    (With<DodgerVisual>, Without<Tagged>),
>;

/// Put a name and hearts over every new dodger.
fn attach_tags(assets: Res<AssetServer>, dodgers: NewDodgers, mut commands: Commands) {
    for (entity, dodger, hearts) in &dodgers {
        let image = assets.load(HEART_IMAGE);
        let color = player_color(dodger.color);
        spawn_tag(&mut commands, entity, &dodger.name, color, |label| {
            label
                .spawn((
                    Node {
                        column_gap: px(2),
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|row| {
                    heart_icons(row, &image, entity, hearts.max, 12.0);
                });
        });
    }
}

type NewRiders<'w, 's> =
    Query<'w, 's, (Entity, &'static Cannoneer), (With<Rider>, Without<Tagged>)>;

/// Put a name over every cannon someone takes over.
fn attach_cannoneer_tags(riders: NewRiders, mut commands: Commands) {
    for (entity, crew) in &riders {
        let color = player_color(crew.color);
        spawn_tag(&mut commands, entity, &crew.name, color, |_| {});
    }
}

/// Put a tag over `over` with `name` in `color`, and `more` under it.
fn spawn_tag(
    commands: &mut Commands,
    over: Entity,
    name: &str,
    color: Color,
    more: impl FnOnce(&mut ChildSpawnerCommands),
) {
    commands.entity(over).insert(Tagged);
    commands
        .spawn((
            Tag { over },
            Node {
                position_type: PositionType::Absolute,
                width: px(TAG_WIDTH),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Visibility::Hidden,
            Pickable::IGNORE,
            DespawnOnExit(PHASE),
        ))
        .with_children(|tag| {
            tag.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    row_gap: px(1),
                    padding: UiRect::axes(px(7), px(3)),
                    border_radius: BorderRadius::all(px(6)),
                    ..default()
                },
                BackgroundColor(TAG_BACKGROUND),
                Pickable::IGNORE,
            ))
            .with_children(|label| {
                label.spawn((
                    Text::new(name),
                    TextFont::from_font_size(14.0),
                    TextColor(color),
                    Pickable::IGNORE,
                ));
                more(label);
            });
        });
}

/// Keep each tag over whoever it's for, and take it away with them.
fn move_tags(
    camera: Option<Single<(&Camera, &GlobalTransform), With<GameplayCamera>>>,
    tagged: Query<&GlobalTransform, With<Tagged>>,
    mut tags: Query<(Entity, &Tag, &mut Node, &mut Visibility, &mut ZIndex)>,
    mut commands: Commands,
) {
    let Some(camera) = camera else {
        return;
    };
    let (camera, camera_transform) = *camera;
    for (entity, tag, mut node, mut visibility, mut z_index) in &mut tags {
        let Ok(player) = tagged.get(tag.over) else {
            commands.entity(entity).despawn();
            continue;
        };
        let feet = player.translation();
        let shown = camera.world_to_viewport(camera_transform, feet + Vec3::Y * TAG_HEIGHT);
        let Ok(at) = shown else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        node.left = px(at.x - TAG_WIDTH * 0.5);
        // Its bottom is on that point: this is about how tall it is.
        node.top = px(at.y - 40.0);
        visibility.set_if_neq(Visibility::Inherited);
        // Nearer dodgers' tags go on top.
        z_index.set_if_neq(ZIndex(-(CAMERA_EYE.distance(feet) * 10.0) as i32));
    }
}

/// Show this player's hearts, big, once they have a dodger.
fn show_own_hearts(
    assets: Res<AssetServer>,
    own: Query<(Entity, &Hearts), Added<InputMarker<DodgeInput>>>,
    panel: Single<(Entity, &mut Visibility), With<OwnPanel>>,
    mut commands: Commands,
) {
    let Some((dodger, hearts)) = own.iter().next() else {
        return;
    };
    let (panel, mut visibility) = panel.into_inner();
    let image = assets.load(HEART_IMAGE);
    *visibility = Visibility::Inherited;
    commands
        .entity(panel)
        .despawn_children()
        .with_children(|row| heart_icons(row, &image, dodger, hearts.max, 34.0));
}

/// This player's cannon, once they have one.
type OwnCannon = (With<Cannoneer>, With<InputMarker<DodgeInput>>);

/// Tell this player how to fire their cannon as they get it, and again if they change their
/// controls.
fn show_own_cannon(
    controls: Res<Controls>,
    own: Query<(), OwnCannon>,
    new: Query<(), (With<Cannoneer>, Added<InputMarker<DodgeInput>>)>,
    panel: Single<Entity, With<OwnPanel>>,
    mut commands: Commands,
) {
    if !own.is_empty() && (!new.is_empty() || controls.is_changed()) {
        say_in_own_panel(&mut commands, *panel, &cannon_hint(&controls));
    }
}

/// How to aim and fire a cannon, with the first control bound to each.
fn cannon_hint(controls: &Controls) -> String {
    let bound = |verbs: &[Verb]| {
        let names: Vec<String> = verbs
            .iter()
            .filter_map(|&verb| {
                let action = ControlAction::new(Minigame::Dodge, verb);
                controls.get(action).first()
            })
            .map(|control| control.name())
            .collect();
        names.join(" / ")
    };
    let hints = [
        (
            bound(&[Verb::Up, Verb::Left, Verb::Down, Verb::Right]),
            "aim",
        ),
        (bound(&[Verb::Jump]), "fire"),
    ];
    let hints: Vec<String> = hints
        .into_iter()
        .filter(|(names, _)| !names.is_empty())
        .map(|(names, what)| format!("{names}: {what}"))
        .collect();
    format!("You're out, but you have a cannon!\n{}", hints.join("    "))
}

/// Put `line` where this player's hearts were.
fn say_in_own_panel(commands: &mut Commands, panel: Entity, line: &str) {
    commands
        .entity(panel)
        .insert(Visibility::Inherited)
        .despawn_children()
        .with_child((
            Text::new(line),
            TextFont::from_font_size(18.0),
            TextColor(Color::srgb(0.88, 0.90, 1.0)),
        ));
}

/// Tell a player who joined after the start that they're watching.
fn show_watching(
    dodgers: Query<(), Added<Dodger>>,
    own: Query<(), With<InputMarker<DodgeInput>>>,
    panel: Single<(Entity, &Visibility), With<OwnPanel>>,
    mut commands: Commands,
) {
    let (panel, visibility) = *panel;
    if !dodgers.is_empty() && own.is_empty() && *visibility == Visibility::Hidden {
        say_in_own_panel(&mut commands, panel, "Watching this round");
    }
}

/// Tell this player when they're the one who went out. If they get a cannon, [`show_own_cannon`]
/// has more to say.
fn tell_own_player_they_are_out(
    out: On<DodgerKnockedOut>,
    local_client: Query<&LocalId, (With<Client>, With<Connected>)>,
    own_cannon: Query<(), OwnCannon>,
    panel: Single<Entity, With<OwnPanel>>,
    mut commands: Commands,
) {
    if local_peer_id(&local_client) == Some(out.owner) && own_cannon.is_empty() {
        say_in_own_panel(&mut commands, *panel, "You're out! Watching the rest");
    }
}

/// Dim the hearts dodgers have lost.
fn color_hearts(dodgers: Query<&Hearts>, mut icons: Query<(&HeartIcon, &mut ImageNode)>) {
    for (icon, mut image) in &mut icons {
        let has = dodgers
            .get(icon.dodger)
            .is_ok_and(|hearts| icon.index < hearts.left);
        let color = if has { HEART_COLOR } else { LOST_HEART_COLOR };
        if image.color != color {
            image.color = color;
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::KeyCode;

    use super::cannon_hint;
    use crate::controls::{BindingColumn, Control, ControlAction, Controls, Verb};
    use crate::minigames::{Minigame, register_all};

    #[test]
    fn the_hint_at_a_cannon_names_the_bound_controls() {
        register_all();
        let mut controls = Controls::default();
        let hint = |controls: &Controls| {
            let text = cannon_hint(controls);
            text.lines().last().unwrap().to_owned()
        };
        assert_eq!(hint(&controls), "W / A / S / D: aim    Space: fire");

        let jump = ControlAction::new(Minigame::Dodge, Verb::Jump);
        controls.bind(jump, BindingColumn::Primary, Control::Key(KeyCode::KeyK));
        assert_eq!(hint(&controls), "W / A / S / D: aim    K: fire");
        // The last first: clearing the primary key moves the other one up.
        for column in BindingColumn::ALL.into_iter().rev() {
            controls.clear(jump, column);
        }
        assert_eq!(hint(&controls), "W / A / S / D: aim");
    }
}
