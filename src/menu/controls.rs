//! The Controls screen, shown over the main menu or the in-session Escape menu: a sidebar of
//! minigames, and what each action of the picked one is bound to. Opened during a minigame (or its
//! setup screen), it starts on that minigame. Clicking a binding waits for the next key, gamepad
//! button or stick push, and binds it there.

use bevy::ecs::system::SystemParam;
use bevy::input_focus::tab_navigation::TabGroup;
use bevy::input_focus::{AutoFocus, FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, UiSystems};

use super::MenuButton;
use super::gamepad_nav::NavDir;
use super::widgets::{
    CONTROL_BUTTON_WIDTH, HINT_COLOR, button, control_button, label, list_button, menu_button,
    scroll_column, text_slot_width,
};
use crate::app_state::AppState;
use crate::controls::{
    ACTUATION, AimControl, AimSettings, BindingColumn, Control, ControlAction, Controls,
    MAX_SENSITIVITY_PERCENT, MIN_SENSITIVITY_PERCENT, RESERVED_KEY, sensitivity_label,
};
use crate::display::toggle_label;
use crate::minigames::Minigame;
use crate::session::SessionPhase;
use crate::ui::OverlayMenu;

/// The line under the bindings, saying how to change them.
const HINT: &str = "Click a binding, then press a key, mouse or gamepad button, or push a stick.\n\
                    Backspace clears it. Esc cancels.";
/// How wide the column of action names is, in pixels.
const ACTION_COLUMN_WIDTH: f32 = 216.0;
/// Space between the columns, in pixels.
const COLUMN_GAP: f32 = 8.0;
/// Total width of the binding columns and the gaps between them, in pixels.
const CONTROLS_COLUMNS_WIDTH: f32 =
    BindingColumn::ALL.len() as f32 * (CONTROL_BUTTON_WIDTH + COLUMN_GAP) - COLUMN_GAP;
/// Shown on a binding while it waits for input.
const WAITING_LABEL: &str = "Press...";
/// Shown on an empty binding.
const EMPTY_LABEL: &str = "-";
/// Space kept clear above and below everything, in pixels.
const SCREEN_PADDING: f32 = 24.0;
/// How tall the sidebar and the bindings are where the window has room, in pixels: enough for the
/// minigame with the most controls. The same for every minigame, so picking another moves nothing.
const BODY_HEIGHT: f32 = 700.0;
/// Font size of the minigames in the sidebar, in pixels.
const SIDEBAR_FONT_SIZE: f32 = 18.0;
/// The row of the buttons under the bindings (see [`Spot::Bindings`]): below any binding.
const BUTTONS_ROW: usize = usize::MAX;

/// For what's above and below the bindings: keeps its size when the window is short, leaving the
/// bindings to scroll.
fn keep_height() -> Node {
    Node {
        flex_shrink: 0.0,
        ..default()
    }
}

/// Sticks a binding can capture. A trigger reported as an axis (`LeftZ`, `RightZ`) is left out: on
/// some gamepads it rests at -1, which would bind it straight away.
const STICK_AXES: [GamepadAxis; 4] = [
    GamepadAxis::LeftStickX,
    GamepadAxis::LeftStickY,
    GamepadAxis::RightStickX,
    GamepadAxis::RightStickY,
];

/// Controls overlay screen, live rebinding, and disk persistence of changed bindings.
pub(super) struct ControlsMenuPlugin;

impl Plugin for ControlsMenuPlugin {
    fn build(&self, app: &mut App) {
        // After everything that can show another minigame, so its bindings never appear empty.
        app.add_systems(
            PostUpdate,
            (update_control_labels, update_aim_controls)
                .before(UiSystems::Content)
                .run_if(any_with_component::<ControlsScreen>),
        );
        app.add_systems(
            Update,
            (
                (
                    close_controls_on_escape.run_if(not(resource_exists::<Rebinding>)),
                    capture_control.run_if(resource_exists::<Rebinding>),
                )
                    .chain()
                    .run_if(any_with_component::<ControlsScreen>),
                save_controls
                    .run_if(resource_changed::<Controls>.and_then(not(resource_added::<Controls>))),
                save_aim_settings.run_if(
                    resource_exists::<AimSettings>
                        .and_then(resource_changed::<AimSettings>)
                        .and_then(not(resource_added::<AimSettings>)),
                ),
            ),
        );
    }
}

/// Remember changed controls for the next launch. Separate from changing them, so tests of the
/// Controls screen never write to the developer's settings.
fn save_controls(controls: Res<Controls>) {
    controls.save();
}

/// Remember changed aiming preferences for the next launch.
fn save_aim_settings(aim: Res<AimSettings>) {
    aim.save();
}

/// Shows one aiming sensitivity percentage on the Controls screen.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AimValueText(pub AimControl);

/// The Invert Y toggle button on the Controls screen.
#[derive(Component, Debug, Clone, Copy)]
pub struct InvertYButton;

/// The Controls screen.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
#[require(OverlayMenu)]
pub struct ControlsScreen {
    /// The minigame picked in the sidebar, whose controls it shows.
    pub game: Minigame,
}

/// The right-hand side of the Controls screen: the picked minigame's bindings.
#[derive(Component)]
struct BindingsPane;

/// The minigames in the sidebar, from the top. Minigames without controls (such as Mimic) aren't
/// listed.
pub fn listed_games() -> impl Iterator<Item = Minigame> {
    Minigame::ALL
        .into_iter()
        .filter(|game| ControlAction::of(*game).next().is_some())
}

/// The minigame the session is setting up or playing in `phase`, whose controls the screen starts
/// on. `None` outside a minigame, or in one without controls.
pub fn current_minigame(phase: Option<SessionPhase>) -> Option<Minigame> {
    match phase? {
        SessionPhase::Setup(game) | SessionPhase::Playing(game)
            if ControlAction::of(game).next().is_some() =>
        {
            Some(game)
        }
        _ => None,
    }
}

/// Set while one of the screen's bindings waits for the player to press something.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rebinding {
    pub action: ControlAction,
    /// The column it was picked in. What's pressed may land in another: see
    /// [`Controls::landing_column`].
    pub column: BindingColumn,
    /// The binding's button, which gets keyboard focus back when it's done.
    button: Entity,
    /// Whether the frame it started on is over. That frame's press (`Enter` on a focused binding,
    /// say) started it, so it mustn't be bound.
    armed: bool,
}

/// What the player did while a binding waited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Captured {
    /// Pressed the [`RESERVED_KEY`]: leave the binding as it was.
    Cancel,
    /// Pressed `Backspace` or `Delete`: empty the binding.
    Clear,
    /// Pressed or pushed this: bind it.
    Bind(Control),
}

/// Command: show the Controls screen over the current menu, unless it's already there. During a
/// minigame or its setup screen, it starts on that minigame (see [`current_minigame`]).
#[derive(Debug, Clone, Copy)]
pub struct OpenControls;

impl Command for OpenControls {
    type Out = ();

    fn apply(self, world: &mut World) {
        let open = world
            .query_filtered::<(), With<ControlsScreen>>()
            .iter(world)
            .next()
            .is_some();
        if open {
            return;
        }
        let phase = world
            .get_resource::<State<SessionPhase>>()
            .map(|phase| *phase.get());
        let game = current_minigame(phase).unwrap_or(Minigame::ALL[0]);
        debug!("Opening the controls screen");
        // Despawn when leaving whichever top-level state opened this screen (MainMenu or InSession).
        let state = world
            .get_resource::<State<AppState>>()
            .map_or(AppState::MainMenu, |state| *state.get());
        world
            .spawn((
                ControlsScreen { game },
                DespawnOnExit(state),
                // `Tab` stays on this screen.
                TabGroup::modal(),
                // Above the in-session Escape menu (`GlobalZIndex(10)`).
                GlobalZIndex(20),
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100),
                    height: percent(100),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    row_gap: px(8),
                    padding: UiRect::vertical(px(SCREEN_PADDING)),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.05, 0.07, 0.12, 0.96)),
            ))
            .with_children(|screen| {
                screen.spawn((label("Controls", 48.0, Color::WHITE), keep_height()));
                // The sidebar and the bindings: each scrolls when the window is too short for it,
                // leaving the title above and the hint and buttons below in view.
                screen
                    .spawn(Node {
                        height: px(BODY_HEIGHT),
                        min_height: px(0),
                        ..default()
                    })
                    .with_children(|body| {
                        body.spawn(scroll_column(4.0, spawn_sidebar));
                        body.spawn((
                            BindingsPane,
                            Node {
                                flex_direction: FlexDirection::Column,
                                align_items: AlignItems::Center,
                                row_gap: px(8),
                                min_height: px(0),
                                ..default()
                            },
                        ));
                    });
                screen.spawn((
                    label(HINT, 16.0, HINT_COLOR),
                    TextLayout::justify(Justify::Center),
                    keep_height(),
                ));
                screen
                    .spawn(Node {
                        column_gap: px(12),
                        ..keep_height()
                    })
                    .with_children(|buttons| {
                        for (column, (action, text)) in [
                            (MenuButton::ResetGameControls, "Reset game"),
                            (MenuButton::ResetAllControls, "Reset all"),
                            (MenuButton::CloseControls, "Back"),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            buttons.spawn((
                                menu_button(action, text),
                                Spot::Bindings {
                                    row: BUTTONS_ROW,
                                    column,
                                },
                            ));
                        }
                    });
            });
        ShowControlsFor(game).apply(world);
    }
}

/// Spawn a button for each of the [`listed_games`].
fn spawn_sidebar(list: &mut ChildSpawner) {
    let longest_name = listed_games()
        .map(|game| game.info().name.chars().count())
        .max()
        .unwrap_or_default();
    let text_width = text_slot_width(longest_name, SIDEBAR_FONT_SIZE);
    for (row, game) in listed_games().enumerate() {
        list.spawn((
            list_button(
                MenuButton::ShowControls(game),
                game.info().name,
                text_width,
                SIDEBAR_FONT_SIZE,
            ),
            Spot::Sidebar(row),
        ));
    }
}

/// Command: show this minigame's controls on the open Controls screen, and give its first binding
/// keyboard focus, so choosing a minigame leads straight to its controls.
#[derive(Debug, Clone, Copy)]
pub struct ShowControlsFor(pub Minigame);

impl Command for ShowControlsFor {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Self(game) = self;
        let screen = world.query::<&mut ControlsScreen>().single_mut(world);
        let Ok(mut screen) = screen else {
            debug!(
                "Not showing the controls for {}: the controls screen is closed",
                game.info().name
            );
            return;
        };
        screen.game = game;
        debug!("Showing the controls for {}", game.info().name);
        for (button, mut border) in world
            .query::<(&MenuButton, &mut BorderColor)>()
            .iter_mut(world)
        {
            if let MenuButton::ShowControls(listed) = *button {
                *border = BorderColor::all(if listed == game {
                    Color::WHITE
                } else {
                    Color::NONE
                });
            }
        }
        let panes: Vec<Entity> = world
            .query_filtered::<Entity, With<BindingsPane>>()
            .iter(world)
            .collect();
        for pane in panes {
            world
                .entity_mut(pane)
                .despawn_children()
                .with_children(|pane| {
                    pane.spawn(column_headers(game));
                    pane.spawn(scroll_column(8.0, move |list| spawn_bindings(list, game)));
                });
        }
    }
}

/// The row above the bindings, which doesn't scroll with them: the minigame's name over its
/// actions, then each [`BindingColumn`]'s.
fn column_headers(game: Minigame) -> impl Bundle {
    let header = |column: BindingColumn| {
        (
            label(column.name(), 16.0, HINT_COLOR),
            TextLayout::justify(Justify::Center),
            Node {
                width: px(CONTROL_BUTTON_WIDTH),
                ..default()
            },
        )
    };
    let [primary, alt, gamepad] = BindingColumn::ALL.map(header);
    (
        Node {
            column_gap: px(COLUMN_GAP),
            align_items: AlignItems::Center,
            ..keep_height()
        },
        children![
            (
                label(game.info().name, 24.0, HINT_COLOR),
                Node {
                    width: px(ACTION_COLUMN_WIDTH),
                    ..default()
                },
            ),
            primary,
            alt,
            gamepad,
        ],
    )
}

/// Spawn a row for each of `game`'s actions, then the aiming rows if it has any.
fn spawn_bindings(list: &mut ChildSpawner, game: Minigame) {
    let mut rows = 0;
    for action in ControlAction::of(game) {
        list.spawn(Node {
            column_gap: px(COLUMN_GAP),
            align_items: AlignItems::Center,
            ..default()
        })
        .with_children(|row| {
            row.spawn((
                label(action.name(), 20.0, Color::WHITE),
                Node {
                    width: px(ACTION_COLUMN_WIDTH),
                    ..default()
                },
            ));
            for (index, column) in BindingColumn::ALL.into_iter().enumerate() {
                let mut button = row.spawn((
                    control_button(MenuButton::Rebind(action, column)),
                    Spot::Bindings {
                        row: rows,
                        column: index,
                    },
                ));
                if rows == 0 && index == 0 {
                    button.insert(AutoFocus);
                }
            }
        });
        rows += 1;
    }
    if AimSettings::GAMES.contains(&game) {
        list.spawn(aim_header());
        spawn_aim_rows(list, rows);
    }
}

/// Where a button is on the Controls screen, for moving between them with a gamepad (see
/// [`ControlsNav`]).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Spot {
    /// A minigame in the sidebar, counted from the top.
    Sidebar(usize),
    /// A binding or aiming setting on the right, or a button under them (on [`BUTTONS_ROW`]).
    Bindings { row: usize, column: usize },
}

impl Spot {
    /// The spot next to this one in `dir`, out of `spots`: up and down stay in the sidebar or the
    /// bindings, and left from the leftmost binding goes to `picked`, the sidebar's picked
    /// minigame. `None` at an edge.
    fn next(self, dir: NavDir, picked: usize, spots: &[Spot]) -> Option<Spot> {
        let (from_row, from_column) = match self {
            Spot::Sidebar(row) => {
                let next = match dir {
                    NavDir::Up => row.checked_sub(1)?,
                    NavDir::Down => row + 1,
                    NavDir::Left | NavDir::Right => return None,
                };
                return Some(Spot::Sidebar(next)).filter(|next| spots.contains(next));
            }
            Spot::Bindings { row, column } => (row, column),
        };
        let bindings = spots.iter().filter_map(|spot| match *spot {
            Spot::Bindings { row, column } => Some((row, column)),
            Spot::Sidebar(_) => None,
        });
        let next = match dir {
            NavDir::Left => bindings
                .filter(|&(row, column)| row == from_row && column < from_column)
                .max_by_key(|&(_, column)| column),
            NavDir::Right => bindings
                .filter(|&(row, column)| row == from_row && column > from_column)
                .min_by_key(|&(_, column)| column),
            // The closest row that has any, then the closest column on it.
            NavDir::Up | NavDir::Down => bindings
                .filter(|&(row, _)| match dir {
                    NavDir::Up => row < from_row,
                    _ => row > from_row,
                })
                .min_by_key(|&(row, column)| {
                    (row.abs_diff(from_row), column.abs_diff(from_column))
                }),
        };
        match next {
            Some((row, column)) => Some(Spot::Bindings { row, column }),
            None if dir == NavDir::Left => Some(Spot::Sidebar(picked)),
            None => None,
        }
    }
}

/// What pushing a direction on a gamepad does on the Controls screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ControlsStep {
    /// Give this button keyboard focus.
    Focus(Entity),
    /// Press this button: right from a minigame in the sidebar picks it, like `A`.
    Press(Entity),
}

/// Gamepad movement on the Controls screen, which has two columns where other menus have one:
/// left and right move between the sidebar and the bindings, up and down within each.
#[derive(SystemParam)]
pub(super) struct ControlsNav<'w, 's> {
    screens: Query<'w, 's, &'static ControlsScreen>,
    spots: Query<'w, 's, (Entity, &'static Spot)>,
}

impl ControlsNav<'_, '_> {
    /// Whether the Controls screen is open, so this moves around it.
    pub(super) fn is_open(&self) -> bool {
        !self.screens.is_empty()
    }

    /// What `dir` does with keyboard focus on `focus`. `None` at an edge.
    pub(super) fn step(&self, focus: Option<Entity>, dir: NavDir) -> Option<ControlsStep> {
        let shown = self.screens.iter().next()?.game;
        let next = match focus.and_then(|focus| self.spots.get(focus).ok()) {
            Some((game, Spot::Sidebar(_))) if dir == NavDir::Right => {
                return Some(ControlsStep::Press(game));
            }
            Some((_, from)) => {
                let picked = listed_games().position(|game| game == shown)?;
                let spots: Vec<Spot> = self.spots.iter().map(|(_, spot)| *spot).collect();
                from.next(dir, picked, &spots)?
            }
            None => Spot::Bindings { row: 0, column: 0 },
        };
        self.spots
            .iter()
            .find(|(_, spot)| **spot == next)
            .map(|(entity, _)| ControlsStep::Focus(entity))
    }
}

/// Command: close the Controls screen, and give keyboard focus back to the main menu's Controls
/// button.
#[derive(Debug, Clone, Copy)]
pub struct CloseControls;

impl Command for CloseControls {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.remove_resource::<Rebinding>();
        let screens: Vec<Entity> = world
            .query_filtered::<Entity, With<ControlsScreen>>()
            .iter(world)
            .collect();
        if screens.is_empty() {
            return;
        }
        for screen in screens {
            world.despawn(screen);
        }
        debug!("Closed the controls screen");
        let button = world
            .query::<(Entity, &MenuButton)>()
            .iter(world)
            .find(|(_, button)| **button == MenuButton::Controls)
            .map(|(entity, _)| entity);
        if let (Some(button), Some(mut focus)) = (button, world.get_resource_mut::<InputFocus>()) {
            focus.set(button, FocusCause::Navigated);
        }
    }
}

/// Command: put the controls of the minigame the Controls screen shows (see
/// [`ControlsScreen::game`]) back to their defaults. The aiming settings stay as they are, as
/// other minigames use them too: only [`ResetAllControls`] resets those.
#[derive(Debug, Clone, Copy)]
pub struct ResetGameControls;

impl Command for ResetGameControls {
    type Out = ();

    fn apply(self, world: &mut World) {
        let screen = world.query::<&ControlsScreen>().iter(world).next();
        let Some(game) = screen.map(|screen| screen.game) else {
            debug!("Not resetting a minigame's controls: the controls screen is closed");
            return;
        };
        let mut reset = world.resource::<Controls>().clone();
        reset.reset(game);
        reset_controls(world, reset, None, game.info().name);
    }
}

/// Command: put every minigame's controls, and the aiming settings, back to their defaults.
#[derive(Debug, Clone, Copy)]
pub struct ResetAllControls;

impl Command for ResetAllControls {
    type Out = ();

    fn apply(self, world: &mut World) {
        let aim = Some(AimSettings::default());
        reset_controls(world, Controls::default(), aim, "every minigame");
    }
}

/// Replace the controls with `controls`, and the aiming settings with `aim` if given, only
/// touching (and so saving) what differs. `which` says whose they are, for the log.
fn reset_controls(world: &mut World, controls: Controls, aim: Option<AimSettings>, which: &str) {
    world.remove_resource::<Rebinding>();
    let mut changed = world.resource_mut::<Controls>().set_if_neq(controls);
    if let Some(aim) = aim
        && let Some(mut current) = world.get_resource_mut::<AimSettings>()
    {
        changed |= current.set_if_neq(aim);
    }
    if changed {
        info!("Controls for {which} reset to the defaults");
    } else {
        debug!("Not resetting the controls for {which}: they're already the defaults");
    }
}

/// Command: make `action`'s `column` wait for the next key, gamepad button or stick push. Takes
/// keyboard focus off its `button`, or `Enter` and `Space` would press it again instead.
#[derive(Debug, Clone, Copy)]
pub struct StartRebinding {
    pub action: ControlAction,
    /// The column it was picked in. What's pressed may land in another: see
    /// [`Controls::landing_column`].
    pub column: BindingColumn,
    pub button: Entity,
}

impl Command for StartRebinding {
    type Out = ();

    fn apply(self, world: &mut World) {
        debug!("{} waits for a control", describe(self.action, self.column));
        world.insert_resource(Rebinding {
            action: self.action,
            column: self.column,
            button: self.button,
            armed: false,
        });
        if let Some(mut focus) = world.get_resource_mut::<InputFocus>() {
            focus.clear();
        }
    }
}

/// "Racing: Accelerate, Primary", for the log.
fn describe(action: ControlAction, column: BindingColumn) -> String {
    format!(
        "{}: {}, {}",
        action.game.info().name,
        action.name(),
        column.name()
    )
}

/// What the player pressed this frame, if anything a binding takes: a key (`Esc` cancels,
/// `Backspace` or `Delete` clears), a released mouse button, a gamepad button, or a stick pushed
/// at least [`ACTUATION`].
///
/// Mouse buttons are captured on release (while [`on_menu_button`](super::on_menu_button) ignores
/// clicks during [`Rebinding`]), so binding `Mouse left` while the cursor is over a button never
/// triggers that button on release.
pub fn captured_input<'a>(
    keys: &ButtonInput<KeyCode>,
    mouse: &ButtonInput<MouseButton>,
    gamepads: impl IntoIterator<Item = &'a Gamepad>,
) -> Option<Captured> {
    if keys.just_pressed(RESERVED_KEY) {
        return Some(Captured::Cancel);
    }
    if keys.any_just_pressed([KeyCode::Backspace, KeyCode::Delete]) {
        return Some(Captured::Clear);
    }
    if let Some(&key) = keys.get_just_pressed().next() {
        return Some(Captured::Bind(Control::Key(key)));
    }
    if let Some(&button) = mouse.get_just_released().next() {
        return Some(Captured::Bind(Control::Mouse(button)));
    }
    for gamepad in gamepads {
        if let Some(&button) = gamepad.get_just_pressed().next() {
            return Some(Captured::Bind(Control::Button(button)));
        }
        for axis in STICK_AXES {
            let value = gamepad.get(axis).unwrap_or_default();
            if value.abs() >= ACTUATION {
                return Some(Captured::Bind(Control::Stick {
                    axis,
                    positive: value > 0.0,
                }));
            }
        }
    }
    None
}

/// While a binding waits: bind whatever the player presses there (see [`captured_input`]), then
/// give its button keyboard focus back. Saving is left to the menu (see
/// [`save_controls`](super::save_controls)).
pub(super) fn capture_control(
    mut rebinding: ResMut<Rebinding>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    gamepads: Query<&Gamepad>,
    mut controls: ResMut<Controls>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    if !rebinding.armed {
        rebinding.armed = true;
        return;
    }
    let Some(captured) = captured_input(&keys, &mouse, gamepads) else {
        return;
    };
    let Rebinding {
        action,
        column,
        button,
        ..
    } = *rebinding;
    let what = describe(action, column);
    match captured {
        Captured::Cancel => debug!("{what} stays {}", binding_label(&controls, action, column)),
        Captured::Clear => match controls.clear(action, column) {
            Some(old) => info!("{what}: {} -> nothing", old.name()),
            None => debug!("{what} stays empty"),
        },
        Captured::Bind(control) => {
            let column = controls.landing_column(action, column, control);
            let what = describe(action, column);
            let old = controls.in_column(action, column);
            if old == Some(control) {
                debug!("{what} stays {}", control.name());
            } else {
                let taken_from = controls.bind(action, column, control);
                info!(
                    "{what}: {} -> {}{}",
                    old.map_or_else(|| "nothing".into(), Control::name),
                    control.name(),
                    taken_from.map_or_else(String::new, |other| format!(
                        " (taken from {})",
                        other.name()
                    ))
                );
            }
        }
    }
    commands.remove_resource::<Rebinding>();
    focus.set(button, FocusCause::Navigated);
}

/// What `action`'s `column` shows when it isn't waiting.
pub fn binding_label(controls: &Controls, action: ControlAction, column: BindingColumn) -> String {
    controls
        .in_column(action, column)
        .map_or_else(|| EMPTY_LABEL.into(), Control::name)
}

/// Show each binding's control, or that it waits for one.
pub(super) fn update_control_labels(
    controls: Res<Controls>,
    rebinding: Option<Res<Rebinding>>,
    buttons: Query<(&MenuButton, &Children)>,
    mut texts: Query<&mut Text>,
) {
    for (button, children) in &buttons {
        let MenuButton::Rebind(action, column) = *button else {
            continue;
        };
        let waiting = rebinding
            .as_ref()
            .is_some_and(|rebinding| rebinding.action == action && rebinding.column == column);
        let shown = if waiting {
            WAITING_LABEL.into()
        } else {
            binding_label(&controls, action, column)
        };
        for child in children.iter() {
            if let Ok(mut text) = texts.get_mut(child)
                && text.0 != shown
            {
                text.0.clone_from(&shown);
            }
        }
    }
}

/// The line and header between the bindings and the aiming settings. It names the minigames that
/// share them, as each has them on its own page.
fn aim_header() -> impl Bundle {
    let names = AimSettings::GAMES.map(|game| game.info().name);
    let games = match names.as_slice() {
        [] => String::new(),
        [only] => (*only).to_string(),
        [head @ .., last] => format!("{} and {last}", head.join(", ")),
    };
    (
        Node {
            width: px(ACTION_COLUMN_WIDTH + COLUMN_GAP + CONTROLS_COLUMNS_WIDTH),
            margin: UiRect::top(px(6)),
            padding: UiRect::top(px(8)),
            border: UiRect::top(px(1)),
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            ..default()
        },
        BorderColor::all(HINT_COLOR.with_alpha(0.4)),
        children![
            label("Camera / Aim", 20.0, HINT_COLOR),
            label(format!("Shared by {games}"), 16.0, HINT_COLOR),
        ],
    )
}

/// Spawn the aiming settings (mouse sensitivity, gamepad look speed, and Invert Y) in the same
/// columns as the binding rows above them. The first is on `first_row` (see [`Spot::Bindings`]).
fn spawn_aim_rows(list: &mut ChildSpawner, first_row: usize) {
    let spot = |row, column| Spot::Bindings {
        row: first_row + row,
        column,
    };
    let row_node = || Node {
        column_gap: px(COLUMN_GAP),
        align_items: AlignItems::Center,
        ..default()
    };
    let row_name = |name| {
        (
            label(name, 20.0, Color::WHITE),
            Node {
                width: px(ACTION_COLUMN_WIDTH),
                ..default()
            },
        )
    };
    for (index, control) in AimControl::ALL.into_iter().enumerate() {
        let step = |steps, text| {
            button(
                MenuButton::ChangeAimSensitivity(control, steps),
                text,
                CONTROL_BUTTON_WIDTH,
                24.0,
            )
        };
        list.spawn(row_node()).with_children(|row| {
            row.spawn(row_name(control.name()));
            row.spawn((step(-1, "-"), spot(index, 0)));
            row.spawn((
                Node {
                    width: px(CONTROL_BUTTON_WIDTH),
                    justify_content: JustifyContent::Center,
                    ..default()
                },
                children![(
                    AimValueText(control),
                    label("", 20.0, Color::WHITE),
                    TextLayout::no_wrap(),
                )],
            ));
            row.spawn((step(1, "+"), spot(index, BindingColumn::ALL.len() - 1)));
        });
    }
    list.spawn(row_node()).with_children(|row| {
        row.spawn(row_name("Invert Y"));
        row.spawn((
            InvertYButton,
            button(MenuButton::ToggleInvertY, "", CONTROLS_COLUMNS_WIDTH, 18.0),
            spot(AimControl::ALL.len(), 0),
        ));
    });
}

/// Keep the sensitivity percentages, limit states, and Invert Y toggle label in sync
/// with [`AimSettings`].
pub(super) fn update_aim_controls(
    aim: Option<Res<AimSettings>>,
    mut values: Query<(&AimValueText, &mut Text)>,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    invert_buttons: Query<&Children, With<InvertYButton>>,
    mut texts: Query<&mut Text, Without<AimValueText>>,
    mut commands: Commands,
) {
    let aim = aim.map(|aim| *aim).unwrap_or_default();
    for (AimValueText(control), mut text) in &mut values {
        let shown = sensitivity_label(aim.get(*control));
        if text.0 != shown {
            text.0 = shown;
        }
    }
    for (entity, button, disabled) in &buttons {
        let MenuButton::ChangeAimSensitivity(control, steps) = *button else {
            continue;
        };
        let value = aim.get(control);
        let at_limit = (steps < 0 && value <= MIN_SENSITIVITY_PERCENT)
            || (steps > 0 && value >= MAX_SENSITIVITY_PERCENT);
        match (at_limit, disabled) {
            (true, false) => {
                commands.entity(entity).insert(InteractionDisabled);
            }
            (false, true) => {
                commands.entity(entity).remove::<InteractionDisabled>();
            }
            _ => {}
        }
    }
    let invert_shown = toggle_label(aim.invert_y);
    for children in &invert_buttons {
        for child in children.iter() {
            if let Ok(mut text) = texts.get_mut(child)
                && text.0 != invert_shown
            {
                text.0 = invert_shown.to_string();
            }
        }
    }
}

/// `Esc` or gamepad `B` closes the screen, unless a binding is waiting: then it only cancels or
/// binds that.
pub(super) fn close_controls_on_escape(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    mut commands: Commands,
) {
    let close = keys.just_pressed(RESERVED_KEY)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::East));
    if close {
        commands.queue(CloseControls);
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::input_focus::InputFocus;
    use bevy::prelude::*;
    use bevy::ui::UiGlobalTransform;
    use bevy::ui_widgets::ScrollArea;
    use bevy_enhanced_input::prelude::{Action, TriggerState};

    use super::{
        BUTTONS_ROW, Captured, CloseControls, ControlsNav, ControlsScreen, ControlsStep,
        OpenControls, Rebinding, ResetAllControls, ResetGameControls, ShowControlsFor, Spot,
        StartRebinding, binding_label, capture_control, captured_input, listed_games,
        update_aim_controls, update_control_labels,
    };
    use crate::app_state::AppState;
    use crate::controls::{
        AimSettings, BindingColumn, Control, ControlAction, Controls, ControlsPlugin, Verb,
        actions, fired,
    };
    use crate::minigames::{Minigame, register_all};
    use crate::session::SessionPhase;

    const THROTTLE: ControlAction = ControlAction::new(Minigame::Racing, Verb::Throttle);
    const BRAKE: ControlAction = ControlAction::new(Minigame::Racing, Verb::Brake);
    const STEER_LEFT: ControlAction = ControlAction::new(Minigame::Racing, Verb::Left);
    use crate::menu::MenuButton;
    use crate::menu::gamepad_nav::NavDir;
    use crate::menu::widgets::tests::{assert_texts_fit_their_buttons, text_layout_app};

    fn captured(
        keys: &[KeyCode],
        mouse_released: &[MouseButton],
        gamepad: Option<Gamepad>,
    ) -> Option<Captured> {
        let mut input = ButtonInput::default();
        for &key in keys {
            input.press(key);
        }
        let mut mouse = ButtonInput::default();
        for &button in mouse_released {
            mouse.press(button);
            mouse.release(button);
        }
        captured_input(&input, &mouse, gamepad.as_ref())
    }

    #[test]
    fn a_key_press_is_captured() {
        assert_eq!(
            captured(&[KeyCode::KeyK], &[], None),
            Some(Captured::Bind(Control::Key(KeyCode::KeyK)))
        );
        assert_eq!(captured(&[], &[], None), None);
    }

    #[test]
    fn a_mouse_button_is_captured_on_release() {
        assert_eq!(
            captured(&[], &[MouseButton::Left], None),
            Some(Captured::Bind(Control::Mouse(MouseButton::Left)))
        );
        // Pressing without releasing yet waits for release.
        let keys = ButtonInput::default();
        let mut mouse = ButtonInput::default();
        mouse.press(MouseButton::Left);
        assert_eq!(captured_input(&keys, &mouse, None), None);
    }

    #[test]
    fn escape_cancels_and_backspace_or_delete_clears() {
        assert_eq!(
            captured(&[KeyCode::Escape], &[], None),
            Some(Captured::Cancel)
        );
        assert_eq!(
            captured(&[KeyCode::Backspace], &[], None),
            Some(Captured::Clear)
        );
        assert_eq!(
            captured(&[KeyCode::Delete], &[], None),
            Some(Captured::Clear)
        );
    }

    #[test]
    fn a_gamepad_button_is_captured() {
        let mut gamepad = Gamepad::default();
        gamepad.digital_mut().press(GamepadButton::South);
        assert_eq!(
            captured(&[], &[], Some(gamepad)),
            Some(Captured::Bind(Control::Button(GamepadButton::South)))
        );
    }

    #[test]
    fn a_stick_pushed_far_enough_is_captured_with_its_direction() {
        let pushed = |axis, value| {
            let mut gamepad = Gamepad::default();
            gamepad.analog_mut().set(axis, value);
            captured(&[], &[], Some(gamepad))
        };
        assert_eq!(
            pushed(GamepadAxis::LeftStickX, -0.9),
            Some(Captured::Bind(Control::Stick {
                axis: GamepadAxis::LeftStickX,
                positive: false
            }))
        );
        assert_eq!(pushed(GamepadAxis::RightStickY, 0.2), None);
        // A trigger resting as an axis is ignored.
        assert_eq!(pushed(GamepadAxis::LeftZ, -1.0), None);
    }

    /// A world waiting for a control for racing's Accelerate, first binding.
    fn waiting_for_throttle() -> (World, Entity) {
        register_all();
        let mut world = World::new();
        world.init_resource::<ButtonInput<KeyCode>>();
        world.init_resource::<ButtonInput<MouseButton>>();
        world.init_resource::<Controls>();
        world.init_resource::<InputFocus>();
        let button = world.spawn_empty().id();
        world.commands().queue(StartRebinding {
            action: THROTTLE,
            column: BindingColumn::Primary,
            button,
        });
        world.flush();
        (world, button)
    }

    fn press(world: &mut World, key: KeyCode) {
        let mut keys = world.resource_mut::<ButtonInput<KeyCode>>();
        keys.clear();
        keys.press(key);
    }

    #[test]
    fn a_waiting_binding_takes_the_next_press_but_not_the_one_that_started_it() {
        let (mut world, button) = waiting_for_throttle();
        // Enter pressed the binding's button this frame.
        press(&mut world, KeyCode::Enter);
        world.run_system_once(capture_control).unwrap();
        assert!(world.contains_resource::<Rebinding>());
        assert_eq!(
            world.resource::<Controls>().get(THROTTLE)[0],
            Control::Key(KeyCode::KeyW)
        );

        press(&mut world, KeyCode::KeyK);
        world.run_system_once(capture_control).unwrap();
        assert!(!world.contains_resource::<Rebinding>());
        let controls = world.resource::<Controls>();
        assert_eq!(
            binding_label(controls, THROTTLE, BindingColumn::Primary),
            "K"
        );
        assert_eq!(world.resource::<InputFocus>().get(), Some(button));
    }

    #[test]
    fn escape_leaves_the_binding_as_it_was() {
        let (mut world, _) = waiting_for_throttle();
        world.run_system_once(capture_control).unwrap();
        press(&mut world, KeyCode::Escape);
        world.run_system_once(capture_control).unwrap();
        assert!(!world.contains_resource::<Rebinding>());
        assert_eq!(*world.resource::<Controls>(), Controls::default());
    }

    #[test]
    fn backspace_empties_the_binding() {
        let (mut world, _) = waiting_for_throttle();
        world.run_system_once(capture_control).unwrap();
        press(&mut world, KeyCode::Backspace);
        world.run_system_once(capture_control).unwrap();
        let controls = world.resource::<Controls>();
        assert_eq!(
            binding_label(controls, THROTTLE, BindingColumn::Primary),
            "Up"
        );
        assert_eq!(binding_label(controls, THROTTLE, BindingColumn::Alt), "-");
        assert_eq!(
            binding_label(controls, THROTTLE, BindingColumn::Gamepad),
            "Pad RT"
        );
    }

    /// The text on `action`'s binding in `column`.
    fn shown(world: &mut World, action: ControlAction, column: BindingColumn) -> String {
        let mut buttons = world.query::<(&MenuButton, &Children)>();
        let child = buttons
            .iter(world)
            .find(|(button, _)| **button == MenuButton::Rebind(action, column))
            .map(|(_, children)| children[0])
            .unwrap();
        world.get::<Text>(child).unwrap().0.clone()
    }

    /// Whether the minigame sees its Fire control held.
    fn firing(app: &mut App) -> bool {
        app.world_mut()
            .query_filtered::<&TriggerState, With<Action<actions::Fire>>>()
            .single(app.world())
            .is_ok_and(fired)
    }

    #[test]
    fn clicks_in_an_open_menu_do_not_fire_in_the_minigame() {
        register_all();
        for game in [Minigame::Shootout, Minigame::Shooter3d] {
            let mut app = App::new();
            app.add_plugins((
                MinimalPlugins,
                bevy::input::InputPlugin,
                bevy::state::app::StatesPlugin,
                ControlsPlugin,
            ));
            app.init_state::<AppState>();
            app.add_sub_state::<SessionPhase>();
            app.finish();
            app.cleanup();
            app.world_mut()
                .resource_mut::<NextState<AppState>>()
                .set(AppState::InSession);
            app.update();
            app.world_mut()
                .resource_mut::<NextState<SessionPhase>>()
                .set(SessionPhase::Playing(game));
            app.update();

            let click = |app: &mut App, down: bool| {
                let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
                if down {
                    mouse.press(MouseButton::Left);
                } else {
                    mouse.release(MouseButton::Left);
                }
                app.update();
            };
            click(&mut app, true);
            assert!(firing(&mut app), "{game:?}: fires while playing");

            // Opening a menu lets go of what's held, and clicks in it are only for the menu.
            app.world_mut().commands().queue(OpenControls);
            app.update();
            app.update();
            assert!(!firing(&mut app), "{game:?}: stops when a menu opens");
            click(&mut app, false);
            click(&mut app, true);
            assert!(!firing(&mut app), "{game:?}: a click in the menu fired");

            // Changing a control there rebuilds them all, which mustn't wake them up.
            app.world_mut().resource_mut::<Controls>().bind(
                ControlAction::new(game, Verb::Fire),
                BindingColumn::Alt,
                Control::Key(KeyCode::KeyK),
            );
            app.update();
            app.update();
            assert!(!firing(&mut app), "{game:?}: rebinding in the menu fired");

            // The click that closes it acts on release, so it doesn't fire either.
            click(&mut app, false);
            app.world_mut().commands().queue(CloseControls);
            app.update();
            app.update();
            assert!(!firing(&mut app), "{game:?}: closing the menu fired");
            click(&mut app, true);
            assert!(firing(&mut app), "{game:?}: fires again once it's closed");
        }
    }

    /// The bindings on the screen.
    fn shown_bindings(world: &mut World) -> Vec<ControlAction> {
        world
            .query::<&MenuButton>()
            .iter(world)
            .filter_map(|button| match *button {
                MenuButton::Rebind(action, _) => Some(action),
                _ => None,
            })
            .collect()
    }

    /// The minigames in the sidebar, from the top, and whether each is outlined as the picked one.
    fn sidebar(world: &mut World) -> Vec<(Minigame, bool)> {
        let mut games: Vec<(usize, Minigame, bool)> = world
            .query::<(&Spot, &MenuButton, &BorderColor)>()
            .iter(world)
            .filter_map(|(spot, button, border)| match (*spot, *button) {
                (Spot::Sidebar(row), MenuButton::ShowControls(game)) => {
                    Some((row, game, *border != BorderColor::all(Color::NONE)))
                }
                _ => None,
            })
            .collect();
        games.sort_by_key(|(row, ..)| *row);
        games
            .into_iter()
            .map(|(_, game, picked)| (game, picked))
            .collect()
    }

    #[test]
    fn opening_the_screen_twice_doesnt_stack_another() {
        register_all();
        let mut world = World::new();
        world.init_resource::<Controls>();
        world.commands().queue(OpenControls);
        world.commands().queue(OpenControls);
        world.flush();
        let screens = world
            .query_filtered::<(), With<ControlsScreen>>()
            .iter(&world)
            .count();
        assert_eq!(screens, 1);
    }

    #[test]
    fn picking_a_minigame_shows_every_binding_of_its_actions_and_no_others() {
        register_all();
        let mut world = World::new();
        world.init_resource::<Controls>();
        world.init_resource::<InputFocus>();
        world.commands().queue(OpenControls);
        world.flush();
        assert!(listed_games().all(|game| game != Minigame::Mimic));
        for picked in listed_games() {
            world.commands().queue(ShowControlsFor(picked));
            world.flush();
            let shown = shown_bindings(&mut world);
            assert_eq!(
                shown.len(),
                ControlAction::of(picked).count() * BindingColumn::ALL.len()
            );
            assert!(shown.iter().all(|action| action.game == picked));
            let expected: Vec<(Minigame, bool)> =
                listed_games().map(|game| (game, game == picked)).collect();
            assert_eq!(sidebar(&mut world), expected);
            // Its first binding is ready to be changed.
            let focused = world.resource::<InputFocus>().get().unwrap();
            let first = ControlAction::of(picked).next().unwrap();
            assert_eq!(
                world.get::<MenuButton>(focused),
                Some(&MenuButton::Rebind(first, BindingColumn::Primary))
            );
        }
    }

    #[test]
    fn bindings_show_their_control_or_that_they_wait_for_one() {
        let mut world = controls_opened_while_racing();
        world.run_system_once(update_control_labels).unwrap();
        assert_eq!(
            shown(&mut world, THROTTLE, BindingColumn::Gamepad),
            "Pad RT"
        );
        assert_eq!(shown(&mut world, STEER_LEFT, BindingColumn::Primary), "A");

        world.insert_resource(Rebinding {
            action: THROTTLE,
            column: BindingColumn::Gamepad,
            button: Entity::PLACEHOLDER,
            armed: true,
        });
        world.run_system_once(update_control_labels).unwrap();
        assert_eq!(
            shown(&mut world, THROTTLE, BindingColumn::Gamepad),
            "Press..."
        );
    }

    #[test]
    fn headers_and_aiming_settings_line_up_with_the_binding_columns() {
        register_all();
        let mut app = text_layout_app(1920, 1080);
        app.init_resource::<Controls>();
        app.add_systems(Update, (update_control_labels, update_aim_controls));
        app.world_mut().commands().queue(OpenControls);
        app.world_mut()
            .commands()
            .queue(ShowControlsFor(Minigame::Melee));
        app.update();
        app.update();
        assert_texts_fit_their_buttons(app.world_mut());

        // The left and right edges of everything that shows `button`, and of every text `text`.
        let edges = |node: &ComputedNode, at: &UiGlobalTransform| {
            let half = node.size().x / 2.0;
            (
                (at.translation.x - half).round(),
                (at.translation.x + half).round(),
            )
        };
        let mut buttons = app
            .world_mut()
            .query::<(&MenuButton, &ComputedNode, &UiGlobalTransform)>();
        let mut of_button = |wanted: &dyn Fn(MenuButton) -> bool| -> Vec<(f32, f32)> {
            let mut found: Vec<(f32, f32)> = buttons
                .iter(app.world())
                .filter(|(button, ..)| wanted(**button))
                .map(|(_, node, at)| edges(node, at))
                .collect();
            found.dedup();
            found
        };
        let columns = BindingColumn::ALL.map(|column| {
            let found = of_button(
                &|button| matches!(button, MenuButton::Rebind(_, other) if other == column),
            );
            assert_eq!(found.len(), 1, "every row has {column:?} in the same place");
            found[0]
        });
        let [primary, alt, gamepad] = columns;
        assert!(primary.1 < alt.0 && alt.1 < gamepad.0);
        for steps in [-1, 1] {
            let expected = if steps < 0 { primary } else { gamepad };
            let found = of_button(
                &|button| matches!(button, MenuButton::ChangeAimSensitivity(_, by) if by == steps),
            );
            assert_eq!(found, [expected], "{steps}");
        }
        let invert = of_button(&|button| button == MenuButton::ToggleInvertY);
        assert_eq!(invert, [(primary.0, gamepad.1)]);

        let mut texts = app
            .world_mut()
            .query::<(&Text, &ComputedNode, &UiGlobalTransform)>();
        for (column, at) in BindingColumn::ALL.into_iter().zip(columns) {
            let header: Vec<(f32, f32)> = texts
                .iter(app.world())
                .filter(|(text, ..)| text.0 == column.name())
                .map(|(_, node, at)| edges(node, at))
                .collect();
            assert_eq!(header, [at], "{column:?}");
        }
    }

    /// Where every button that stays on screen is: the sidebar's and the ones under the bindings.
    fn fixed_buttons(app: &mut App) -> Vec<(MenuButton, Vec2)> {
        let mut buttons: Vec<(MenuButton, Vec2)> = app
            .world_mut()
            .query::<(&MenuButton, &UiGlobalTransform)>()
            .iter(app.world())
            .filter(|(button, _)| {
                matches!(
                    button,
                    MenuButton::ShowControls(_)
                        | MenuButton::ResetGameControls
                        | MenuButton::ResetAllControls
                        | MenuButton::CloseControls
                )
            })
            .map(|(button, at)| (*button, at.translation))
            .collect();
        // Queries don't keep an order.
        buttons.sort_by_key(|(button, _)| format!("{button:?}"));
        buttons
    }

    #[test]
    fn picking_another_minigame_never_moves_the_sidebar_or_the_buttons() {
        register_all();
        // Bevy's default window, a short one and a large one.
        for (width, height) in [(1280, 720), (1000, 480), (1920, 1080)] {
            let mut app = text_layout_app(width, height);
            app.init_resource::<Controls>();
            app.add_systems(Update, (update_control_labels, update_aim_controls));
            app.world_mut().commands().queue(OpenControls);
            app.update();
            app.update();
            let before = fixed_buttons(&mut app);
            for game in listed_games() {
                app.world_mut().commands().queue(ShowControlsFor(game));
                app.update();
                app.update();
                assert_eq!(
                    fixed_buttons(&mut app),
                    before,
                    "{game:?} at {width}x{height}"
                );
                assert_texts_fit_their_buttons(app.world_mut());
                for (button, at) in &before {
                    let below = matches!(button, MenuButton::CloseControls);
                    assert!(!below || at.y + 24.0 <= height as f32, "{button:?} at {at}");
                }
            }
        }
    }

    #[test]
    fn a_gamepad_moves_between_the_sidebar_and_the_bindings() {
        let at = |row, column| Spot::Bindings { row, column };
        let spots = [
            Spot::Sidebar(0),
            Spot::Sidebar(1),
            Spot::Sidebar(2),
            at(0, 0),
            at(0, 1),
            at(0, 2),
            // Aiming: "-" and "+", then one toggle.
            at(1, 0),
            at(1, 2),
            at(2, 0),
            at(BUTTONS_ROW, 0),
            at(BUTTONS_ROW, 1),
        ];
        let next = |from: Spot, dir| from.next(dir, 1, &spots);

        // Up and down stay in the sidebar.
        assert_eq!(next(Spot::Sidebar(0), NavDir::Down), Some(Spot::Sidebar(1)));
        assert_eq!(next(Spot::Sidebar(0), NavDir::Up), None);
        assert_eq!(next(Spot::Sidebar(2), NavDir::Down), None);
        // Left goes along the row, then to the picked minigame.
        assert_eq!(next(at(0, 2), NavDir::Left), Some(at(0, 1)));
        assert_eq!(next(at(0, 0), NavDir::Left), Some(Spot::Sidebar(1)));
        assert_eq!(
            next(at(BUTTONS_ROW, 0), NavDir::Left),
            Some(Spot::Sidebar(1))
        );
        assert_eq!(next(at(0, 0), NavDir::Right), Some(at(0, 1)));
        assert_eq!(next(at(0, 2), NavDir::Right), None);
        // Up and down keep the column, or the closest there is.
        assert_eq!(next(at(0, 2), NavDir::Down), Some(at(1, 2)));
        assert_eq!(next(at(1, 2), NavDir::Down), Some(at(2, 0)));
        assert_eq!(next(at(2, 0), NavDir::Down), Some(at(BUTTONS_ROW, 0)));
        assert_eq!(next(at(BUTTONS_ROW, 1), NavDir::Up), Some(at(2, 0)));
        assert_eq!(next(at(BUTTONS_ROW, 1), NavDir::Down), None);
        assert_eq!(next(at(0, 1), NavDir::Up), None);
    }

    #[test]
    fn right_from_a_minigame_in_the_sidebar_picks_it() {
        let mut world = controls_opened_while_racing();
        let spots: Vec<(Entity, Spot)> = world
            .query::<(Entity, &Spot)>()
            .iter(&world)
            .map(|(entity, spot)| (entity, *spot))
            .collect();
        let button = |spot: Spot| {
            spots
                .iter()
                .find(|(_, other)| *other == spot)
                .map(|(entity, _)| *entity)
                .unwrap()
        };
        let mut step = |focus: Option<Entity>, dir: NavDir| {
            world
                .run_system_once(move |nav: ControlsNav| nav.step(focus, dir))
                .unwrap()
        };
        let first = button(Spot::Bindings { row: 0, column: 0 });
        let racing = listed_games()
            .position(|game| game == Minigame::Racing)
            .unwrap();
        assert_eq!(
            step(Some(button(Spot::Sidebar(0))), NavDir::Right),
            Some(ControlsStep::Press(button(Spot::Sidebar(0))))
        );
        assert_eq!(
            step(Some(first), NavDir::Left),
            Some(ControlsStep::Focus(button(Spot::Sidebar(racing))))
        );
        // Nothing focused (after a click elsewhere, say): start at the first binding.
        assert_eq!(step(None, NavDir::Down), Some(ControlsStep::Focus(first)));
    }

    #[test]
    fn the_screen_starts_on_the_minigame_being_set_up_or_played() {
        use super::current_minigame;
        use crate::session::SessionPhase;

        register_all();
        for game in Minigame::ALL {
            let expected = (game != Minigame::Mimic).then_some(game);
            assert_eq!(
                current_minigame(Some(SessionPhase::Playing(game))),
                expected
            );
            assert_eq!(current_minigame(Some(SessionPhase::Setup(game))), expected);
        }
        for phase in [
            SessionPhase::Lobby,
            SessionPhase::NextRound,
            SessionPhase::NextMatch,
            SessionPhase::Results,
            SessionPhase::Standings,
            SessionPhase::PartyOver,
        ] {
            assert_eq!(current_minigame(Some(phase)), None, "{phase:?}");
        }
        // Outside a session (the main menu).
        assert_eq!(current_minigame(None), None);
    }

    /// A world with the Controls screen opened while racing.
    fn controls_opened_while_racing() -> World {
        use crate::session::SessionPhase;

        register_all();
        let mut world = World::new();
        world.init_resource::<Controls>();
        world.insert_resource(State::new(SessionPhase::Playing(Minigame::Racing)));
        world.commands().queue(OpenControls);
        world.flush();
        world
    }

    #[test]
    fn opened_during_a_minigame_the_screen_shows_its_bindings_and_lists_the_others() {
        let mut world = controls_opened_while_racing();
        let expected: Vec<(Minigame, bool)> = listed_games()
            .map(|game| (game, game == Minigame::Racing))
            .collect();
        assert_eq!(sidebar(&mut world), expected);
        let shown = shown_bindings(&mut world);
        assert_eq!(
            shown.len(),
            ControlAction::of(Minigame::Racing).count() * BindingColumn::ALL.len()
        );
        assert!(shown.iter().all(|action| action.game == Minigame::Racing));
    }

    /// Pong's Up.
    const PONG_UP: ControlAction = ControlAction::new(Minigame::TwoPlayerPong, Verb::Up);

    /// The Controls screen opened while racing, with changed racing, Pong and aiming controls.
    fn changed_controls() -> World {
        let mut world = controls_opened_while_racing();
        let mut controls = Controls::default();
        controls.bind(BRAKE, BindingColumn::Alt, Control::Key(KeyCode::Space));
        controls.bind(PONG_UP, BindingColumn::Primary, Control::Key(KeyCode::KeyI));
        world.insert_resource(controls);
        world.insert_resource(AimSettings {
            mouse_sensitivity: 180,
            ..default()
        });
        world
    }

    #[test]
    fn reset_game_resets_only_the_picked_minigames_bindings() {
        let mut world = changed_controls();
        let changed = world.resource::<Controls>().clone();
        world.commands().queue(ResetGameControls);
        world.flush();
        let controls = world.resource::<Controls>();
        assert_eq!(controls.get(BRAKE), Controls::default().get(BRAKE));
        assert_eq!(controls.get(PONG_UP), changed.get(PONG_UP));

        // It follows the sidebar, and keeps the aiming settings, which another minigame shares.
        for game in [Minigame::Shooter3d, Minigame::TwoPlayerPong] {
            world.commands().queue(ShowControlsFor(game));
            world.commands().queue(ResetGameControls);
            world.flush();
        }
        assert_eq!(*world.resource::<Controls>(), Controls::default());
        assert_eq!(world.resource::<AimSettings>().mouse_sensitivity, 180);
    }

    #[test]
    fn reset_all_resets_every_minigame_and_the_aiming_settings() {
        let mut world = changed_controls();
        world.commands().queue(ResetAllControls);
        world.flush();
        assert_eq!(*world.resource::<Controls>(), Controls::default());
        assert_eq!(*world.resource::<AimSettings>(), AimSettings::default());
    }

    #[test]
    fn the_sidebar_and_bindings_scroll_but_the_buttons_under_them_dont() {
        register_all();
        let mut world = World::new();
        world.init_resource::<Controls>();
        world.commands().queue(OpenControls);
        world.commands().queue(ShowControlsFor(Minigame::Melee));
        world.flush();
        let mut buttons = world.query::<(Entity, &MenuButton)>();
        let buttons: Vec<(Entity, MenuButton)> = buttons
            .iter(&world)
            .map(|(entity, button)| (entity, *button))
            .collect();
        // Whether `entity` is somewhere inside a scroll area.
        let scrolls = |mut entity: Entity| {
            while let Some(parent) = world.get::<ChildOf>(entity) {
                entity = parent.parent();
                if world.get::<ScrollArea>(entity).is_some() {
                    return true;
                }
            }
            false
        };
        for (entity, button) in buttons {
            let should_scroll = matches!(
                button,
                MenuButton::ShowControls(_)
                    | MenuButton::Rebind(..)
                    | MenuButton::ChangeAimSensitivity(..)
                    | MenuButton::ToggleInvertY
            );
            assert_eq!(scrolls(entity), should_scroll, "{button:?}");
        }
    }

    #[test]
    fn shooter3d_controls_show_the_aiming_settings() {
        use super::{AimValueText, InvertYButton};
        use crate::controls::AimControl;
        use crate::session::SessionPhase;

        register_all();
        let mut world = World::new();
        world.init_resource::<Controls>();
        world.insert_resource(AimSettings {
            mouse_sensitivity: 180,
            gamepad_sensitivity: 60,
            invert_y: true,
        });
        world.insert_resource(State::new(SessionPhase::Playing(Minigame::Shooter3d)));
        world.commands().queue(OpenControls);
        world.flush();
        world.run_system_once(update_aim_controls).unwrap();

        let mut shown: Vec<(AimControl, String)> = world
            .query::<(&AimValueText, &Text)>()
            .iter(&world)
            .map(|(AimValueText(control), text)| (*control, text.0.clone()))
            .collect();
        shown.sort_by_key(|(c, _)| AimControl::ALL.iter().position(|a| a == c));
        assert_eq!(
            shown,
            [
                (AimControl::MouseSensitivity, "180%".to_string()),
                (AimControl::GamepadSensitivity, "60%".to_string()),
            ]
        );
        let invert_child = world
            .query_filtered::<&Children, With<InvertYButton>>()
            .single(&world)
            .unwrap()[0];
        assert_eq!(world.get::<Text>(invert_child).unwrap().0, "On");
    }

    #[test]
    fn closing_the_screen_gives_focus_back_to_the_controls_button() {
        register_all();
        let mut world = World::new();
        world.init_resource::<Controls>();
        world.init_resource::<InputFocus>();
        let controls_button = world.spawn(MenuButton::Controls).id();
        world.commands().queue(OpenControls);
        world.flush();

        world.commands().queue(CloseControls);
        world.flush();
        let screens = world
            .query_filtered::<(), With<ControlsScreen>>()
            .iter(&world)
            .count();
        assert_eq!(screens, 0);
        assert_eq!(world.resource::<InputFocus>().get(), Some(controls_button));
    }

    #[test]
    fn gamepad_b_binds_when_rebinding_and_closes_controls_otherwise() {
        use super::close_controls_on_escape;
        use crate::controls::{Control, ControlAction, Verb};
        use crate::minigames::Minigame;

        register_all();
        let mut app = App::new();
        app.init_resource::<Controls>();
        app.init_resource::<InputFocus>();
        app.init_resource::<ButtonInput<KeyCode>>();
        app.init_resource::<ButtonInput<MouseButton>>();
        app.add_systems(
            Update,
            (
                close_controls_on_escape.run_if(not(resource_exists::<Rebinding>)),
                capture_control.run_if(resource_exists::<Rebinding>),
            )
                .chain(),
        );
        app.world_mut().commands().queue(OpenControls);
        app.world_mut().flush();
        let btn = app.world_mut().spawn_empty().id();
        let action = ControlAction::new(Minigame::TwoPlayerPong, Verb::Up);
        app.world_mut().commands().queue(StartRebinding {
            action,
            column: BindingColumn::Primary,
            button: btn,
        });
        app.world_mut().flush();
        // Arm rebinding (first frame after StartRebinding ignores held input).
        app.update();

        let pad = app.world_mut().spawn(Gamepad::default()).id();
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::East);
        app.update();

        assert_eq!(
            app.world()
                .resource::<Controls>()
                .in_column(action, BindingColumn::Gamepad),
            Some(Control::Button(GamepadButton::East)),
            "in its own column, though the keys' was waiting"
        );
        assert!(app.world().get_resource::<Rebinding>().is_none());
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<ControlsScreen>>()
                .iter(app.world())
                .count(),
            1,
            "B must bind instead of closing ControlsScreen"
        );

        // Next B press (now not rebinding) closes ControlsScreen.
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .reset_all();
        app.update();
        app.world_mut()
            .get_mut::<Gamepad>(pad)
            .unwrap()
            .digital_mut()
            .press(GamepadButton::East);
        app.update();
        assert_eq!(
            app.world_mut()
                .query_filtered::<(), With<ControlsScreen>>()
                .iter(app.world())
                .count(),
            0
        );
    }
}
