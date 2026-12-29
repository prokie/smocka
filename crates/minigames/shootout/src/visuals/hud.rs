//! Shootout's HUD: how many are left at the top, and in the corner how many hits this player can
//! still take and the weapon buff they have, or how to fire their paint mortar once they're out.

use std::time::Duration;

use bevy::picking::Pickable;
use bevy::prelude::*;
use lightyear::prelude::LocalTimeline;
use lightyear::prelude::input::native::InputMarker;

use super::pickups::{PICKUP_RAPID_IMAGE, PICKUP_SPREAD_IMAGE};
use crate::gunner::{Gunner, Health};
use crate::mortar::Mortar;
use crate::pickups::{ActiveBuff, BuffKind, GunnerBuff};
use crate::team::Team;
use crate::{PHASE, ShootoutInput};
use smocka_shared::controls::{Controls, Verb};
use smocka_shared::minigames::Minigame;
use smocka_shared::minigames::countdown::{StartTick, has_started};
use smocka_shared::players::player_color;
use smocka_shared::ui::hud::{
    HUD_BOTTOM_SAFE, HUD_EDGE_MARGIN, HUD_PANEL_BG, HUD_PANEL_RADIUS, hud_text,
};

const TEXT_COLOR: Color = Color::srgb(0.88, 0.90, 1.0);
const LAST_HIT_COLOR: Color = Color::srgb(1.0, 0.42, 0.36);
const LOST_HIT_COLOR: Color = Color::srgba(0.55, 0.57, 0.68, 0.45);
const PIP_SIZE: f32 = 14.0;
const BUFF_ICON_SIZE: f32 = 20.0;
/// How long the panel tells how to fire a mortar, in seconds. Then it makes way: it covers a bit of
/// the arena.
const MORTAR_HINT_SECONDS: f32 = 10.0;

/// The panel at the top. Hidden until the gunners have arrived.
#[derive(Component)]
struct LeftPanel;

/// How many gunners are left: of a team, or of everyone when there are none.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct LeftText(Option<Team>);

/// The panel in the corner, and what it shows.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
enum OwnPanel {
    #[default]
    Nothing,
    /// The hits this player can still take, out of `max`, and their buff.
    Hits { max: u32 },
    /// How to fire their mortar.
    Mortar,
    /// That they went out, and have no mortar (yet).
    Out,
    /// That they joined after the start.
    Watching,
}

/// Counts down to when the panel stops telling how to fire a mortar.
#[derive(Component)]
struct HintTimer(Timer);

/// Hit number `.0` of this player, from 0.
#[derive(Component)]
struct HitPip(u32);

#[derive(Component)]
struct HitsText;

/// What shows this player's buff: hidden without one.
#[derive(Component)]
struct BuffIcon;

#[derive(Component)]
struct BuffText;

/// Shows the HUD.
pub(super) struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(PHASE), spawn_hud);
        app.add_systems(
            Update,
            (
                count_who_is_left,
                (show_own_panel, (color_hits, show_buff, hide_mortar_hint)).chain(),
            )
                .run_if(in_state(PHASE)),
        );
    }
}

fn spawn_hud(mut commands: Commands) {
    let left = |team: Option<Team>| {
        let color = team.map_or(TEXT_COLOR, Team::color);
        (
            LeftText(team),
            hud_text("", 20.0, color),
            Node {
                display: Display::None,
                ..default()
            },
        )
    };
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
            LeftPanel,
            panel_node(20.0),
            BackgroundColor(HUD_PANEL_BG),
            Visibility::Hidden,
            Pickable::IGNORE,
            children![left(None), left(Some(Team::Blue)), left(Some(Team::Red))],
        )],
    ));
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            // In the corner over "Esc: menu".
            left: px(HUD_EDGE_MARGIN),
            bottom: px(HUD_BOTTOM_SAFE),
            ..default()
        },
        Pickable::IGNORE,
        DespawnOnExit(PHASE),
        children![(
            OwnPanel::default(),
            HintTimer(Timer::from_seconds(MORTAR_HINT_SECONDS, TimerMode::Once)),
            panel_node(10.0),
            BackgroundColor(HUD_PANEL_BG),
            Visibility::Hidden,
            Pickable::IGNORE,
        )],
    ));
}

/// A panel with things beside each other, `gap` pixels apart.
fn panel_node(gap: f32) -> Node {
    Node {
        column_gap: px(gap),
        align_items: AlignItems::Center,
        padding: UiRect::axes(px(14), px(6)),
        border_radius: BorderRadius::all(px(HUD_PANEL_RADIUS)),
        ..default()
    }
}

/// Show how many gunners are left, or how many on each team.
fn count_who_is_left(
    gunners: Query<&Gunner>,
    mut panel: Single<&mut Visibility, With<LeftPanel>>,
    mut texts: Query<(&LeftText, &mut Text, &mut Node)>,
) {
    // They haven't arrived yet.
    if gunners.is_empty() && **panel == Visibility::Hidden {
        return;
    }
    panel.set_if_neq(Visibility::Inherited);
    let teams = gunners.iter().any(|gunner| gunner.team.is_some());
    for (LeftText(team), mut text, mut node) in &mut texts {
        let shown = team.is_some() == teams;
        let display = if shown { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
        let count = gunners.iter().filter(|gunner| gunner.team == *team).count();
        text.set_if_neq(Text::new(match team {
            Some(team) => format!("{} {count}", team.name()),
            None => format!("{count} left"),
        }));
    }
}

impl OwnPanel {
    /// What to show after `self`: for this player's gunner, which can take `own_max` hits, for
    /// their mortar, or for watching gunners if they have neither.
    fn next(self, own_max: Option<u32>, own_mortar: bool, watching: bool) -> Self {
        match (own_max, self) {
            (Some(max), _) => Self::Hits { max },
            _ if own_mortar => Self::Mortar,
            (None, Self::Hits { .. } | Self::Mortar | Self::Out) => Self::Out,
            _ if watching => Self::Watching,
            _ => Self::Nothing,
        }
    }
}

/// This player's gunner or mortar.
type Own<T> = (With<T>, With<InputMarker<ShootoutInput>>);

/// Fill the corner's panel when there's something else to show, or when this player changes the
/// controls it tells them about.
#[allow(clippy::too_many_arguments)]
fn show_own_panel(
    controls: Res<Controls>,
    timeline: Res<LocalTimeline>,
    start: Option<Single<&StartTick>>,
    own_gunner: Query<(&Gunner, &Health), With<InputMarker<ShootoutInput>>>,
    own_mortar: Query<(), Own<Mortar>>,
    gunners: Query<(), With<Gunner>>,
    panel: Single<(Entity, &mut OwnPanel, &mut HintTimer, &mut Visibility)>,
    mut commands: Commands,
) {
    let (entity, mut shown, mut hint, mut visibility) = panel.into_inner();
    let own = own_gunner.iter().next();
    // Until the start, this player's own gunner may be about to arrive.
    let watching = !gunners.is_empty() && has_started(timeline, start);
    let next = shown.next(
        own.map(|(_, health)| health.max),
        !own_mortar.is_empty(),
        watching,
    );
    let rebound = next == OwnPanel::Mortar && controls.is_changed();
    if next == *shown && !rebound {
        return;
    }
    *shown = next;
    *visibility = match next {
        OwnPanel::Nothing => Visibility::Hidden,
        _ => Visibility::Inherited,
    };
    let mut panel = commands.entity(entity);
    panel.despawn_children();
    let mut say = |line: &str| {
        panel.with_child(hud_text(line, 18.0, TEXT_COLOR));
    };
    match next {
        OwnPanel::Nothing => {}
        OwnPanel::Out => say("You're out! Watching the rest"),
        OwnPanel::Watching => say("Watching this round"),
        OwnPanel::Mortar => {
            hint.0.reset();
            say(&mortar_hint(&controls));
        }
        OwnPanel::Hits { max } => {
            let color = own.map_or(Color::WHITE, |(gunner, _)| player_color(gunner.color));
            panel.with_children(|row| spawn_hits(row, max, color));
        }
    }
}

/// A pip in `color` for each of the `max` hits this player can take, how many that is, and a place
/// for their buff.
fn spawn_hits(row: &mut ChildSpawnerCommands, max: u32, color: Color) {
    row.spawn((
        Node {
            column_gap: px(4),
            ..default()
        },
        Pickable::IGNORE,
    ))
    .with_children(|pips| {
        for index in 0..max {
            pips.spawn((
                HitPip(index),
                Node {
                    width: px(PIP_SIZE),
                    height: px(PIP_SIZE),
                    border_radius: BorderRadius::all(px(3)),
                    ..default()
                },
                BackgroundColor(color),
                Pickable::IGNORE,
            ));
        }
    });
    row.spawn((HitsText, hud_text("", 18.0, TEXT_COLOR)));
    row.spawn((
        BuffIcon,
        ImageNode::default(),
        Node {
            width: px(BUFF_ICON_SIZE),
            height: px(BUFF_ICON_SIZE),
            // The buff is apart from the hits.
            margin: UiRect::left(px(12)),
            display: Display::None,
            ..default()
        },
        Pickable::IGNORE,
    ));
    row.spawn((
        BuffText,
        hud_text("", 18.0, TEXT_COLOR),
        Node {
            display: Display::None,
            ..default()
        },
    ));
}

/// How to aim and fire a mortar, with the first control bound to each.
fn mortar_hint(controls: &Controls) -> String {
    controls.hint(
        Minigame::Shootout,
        "You're out, but you have a paint mortar!",
        &[
            (
                &[Verb::Up, Verb::Left, Verb::Down, Verb::Right],
                "aim (or use the mouse)",
            ),
            (&[Verb::Fire], "fire"),
        ],
    )
}

fn hide_mortar_hint(time: Res<Time>, panel: Single<(&OwnPanel, &mut HintTimer, &mut Visibility)>) {
    let (shown, mut hint, mut visibility) = panel.into_inner();
    if *shown == OwnPanel::Mortar && hint.0.tick(time.delta()).just_finished() {
        *visibility = Visibility::Hidden;
    }
}

fn hits_left(hits: u32) -> String {
    let word = if hits == 1 { "hit" } else { "hits" };
    format!("{hits} {word} left")
}

/// Dim the hits this player has taken, and warn them when the next one is the last.
fn color_hits(
    own: Query<(&Gunner, &Health), With<InputMarker<ShootoutInput>>>,
    mut pips: Query<(&HitPip, &mut BackgroundColor)>,
    text: Option<Single<(&mut Text, &mut TextColor), With<HitsText>>>,
) {
    let (Some((gunner, health)), Some(text)) = (own.iter().next(), text) else {
        return;
    };
    let has = player_color(gunner.color);
    for (HitPip(index), mut color) in &mut pips {
        let has = if *index < health.remaining {
            has
        } else {
            LOST_HIT_COLOR
        };
        color.set_if_neq(BackgroundColor(has));
    }
    let (mut text, mut color) = text.into_inner();
    text.set_if_neq(Text::new(hits_left(health.remaining)));
    color.set_if_neq(TextColor(if health.remaining == 1 {
        LAST_HIT_COLOR
    } else {
        TEXT_COLOR
    }));
}

/// What to call `buff` with `ticks` of `timestep` left of it.
fn buff_label(buff: BuffKind, ticks: i32, timestep: Duration) -> String {
    let left = (ticks.max(0) as f32 * timestep.as_secs_f32()).ceil();
    format!("{} {left} s", buff.name())
}

type BuffLabel = (With<BuffText>, Without<BuffIcon>);

/// Show which buff this player has, and how long they still have it.
fn show_buff(
    assets: Res<AssetServer>,
    timeline: Res<LocalTimeline>,
    fixed: Res<Time<Fixed>>,
    own: Query<&GunnerBuff, With<InputMarker<ShootoutInput>>>,
    icon: Option<Single<(&mut ImageNode, &mut Node), With<BuffIcon>>>,
    text: Option<Single<(&mut Text, &mut Node), BuffLabel>>,
) {
    let (Some(icon), Some(text)) = (icon, text) else {
        return;
    };
    let (mut icon, mut icon_node) = icon.into_inner();
    let (mut text, mut text_node) = text.into_inner();
    let tick = timeline.tick();
    let buff: Option<ActiveBuff> = own
        .iter()
        .find_map(|buff| buff.0.filter(|buff| buff.on(tick).is_some()));
    let display = if buff.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    for node in [&mut icon_node, &mut text_node] {
        if node.display != display {
            node.display = display;
        }
    }
    let Some(ActiveBuff { kind, until }) = buff else {
        return;
    };
    let image = assets.load(match kind {
        BuffKind::Spread => PICKUP_SPREAD_IMAGE,
        BuffKind::RapidFire => PICKUP_RAPID_IMAGE,
    });
    if icon.image != image {
        icon.image = image;
    }
    text.set_if_neq(Text::new(buff_label(kind, until - tick, fixed.timestep())));
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::ecs::system::RunSystemOnce;
    use bevy::prelude::*;
    use lightyear::prelude::PeerId;

    use super::{
        LeftPanel, LeftText, OwnPanel, buff_label, count_who_is_left, hits_left, mortar_hint,
        spawn_hud,
    };
    use crate::gunner::Gunner;
    use crate::pickups::BuffKind;
    use crate::team::Team;
    use smocka_shared::controls::Controls;
    use smocka_shared::minigames::Minigame;

    #[test]
    fn the_hint_at_a_mortar_names_the_bound_controls() {
        crate::register();
        let controls = Controls::defaults_for([Minigame::Shootout]);
        let hint = mortar_hint(&controls);
        assert_eq!(
            hint.lines().last(),
            Some("W / A / S / D: aim (or use the mouse)    Mouse left: fire")
        );
    }

    #[test]
    fn the_corner_goes_from_hits_to_a_mortar_or_to_watching() {
        use OwnPanel::{Hits, Mortar, Nothing, Out, Watching};
        let playing = Nothing.next(Some(3), false, false);
        assert_eq!(playing, Hits { max: 3 });
        assert_eq!(
            playing.next(Some(4), false, true),
            Hits { max: 4 },
            "shield"
        );
        // Out, and a moment later their mortar arrives.
        let out = playing.next(None, false, true);
        assert_eq!(out, Out);
        assert_eq!(out.next(None, true, true), Mortar);
        assert_eq!(out.next(None, false, false), Out, "nobody is left");
        // They never had a gunner.
        assert_eq!(Nothing.next(None, false, false), Nothing);
        assert_eq!(Nothing.next(None, false, true), Watching);
    }

    #[test]
    fn labels_count_down_in_whole_hits_and_seconds() {
        assert_eq!(hits_left(3), "3 hits left");
        assert_eq!(hits_left(1), "1 hit left");
        let tick = Duration::from_nanos(7_812_500);
        let label = |ticks| buff_label(BuffKind::RapidFire, ticks, tick);
        assert_eq!(label(768), "Rapid fire 6 s");
        assert_eq!(label(641), "Rapid fire 6 s");
        assert_eq!(label(1), "Rapid fire 1 s");
    }

    /// The texts shown at the top.
    fn shown(world: &mut World) -> Vec<String> {
        world.run_system_once(count_who_is_left).unwrap();
        let mut texts = world.query_filtered::<(&Text, &Node), With<LeftText>>();
        texts
            .iter(world)
            .filter(|(_, node)| node.display != Display::None)
            .map(|(text, _)| text.0.clone())
            .collect()
    }

    fn gunner(id: u64, team: Option<Team>) -> Gunner {
        Gunner {
            owner: PeerId::Netcode(id),
            name: String::new(),
            color: 0,
            team,
        }
    }

    #[test]
    fn the_top_counts_everyone_or_each_team() {
        let mut world = World::new();
        world.run_system_once(spawn_hud).unwrap();
        assert!(shown(&mut world).is_empty());
        let mut panel = world.query_filtered::<&Visibility, With<LeftPanel>>();
        assert_eq!(*panel.single(&world).unwrap(), Visibility::Hidden);

        let ada = world.spawn(gunner(1, None)).id();
        let bo = world.spawn(gunner(2, None)).id();
        assert_eq!(shown(&mut world), ["2 left"]);
        assert_eq!(*panel.single(&world).unwrap(), Visibility::Inherited);
        world.despawn(ada);
        assert_eq!(shown(&mut world), ["1 left"]);
        world.despawn(bo);
        assert_eq!(shown(&mut world), ["0 left"]);

        let mut world = World::new();
        world.run_system_once(spawn_hud).unwrap();
        world.spawn(gunner(1, Some(Team::Blue)));
        world.spawn(gunner(2, Some(Team::Blue)));
        let red = world.spawn(gunner(3, Some(Team::Red))).id();
        assert_eq!(shown(&mut world), ["Blue 2", "Red 1"]);
        world.despawn(red);
        assert_eq!(shown(&mut world), ["Blue 2", "Red 0"]);
    }
}
