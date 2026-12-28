//! The Display screen, shown over the main menu or the in-session Escape menu: live FPS counter
//! toggle, fullscreen, `VSync`, 3D field of view, 3D shadows, and 3D glow.

use bevy::input_focus::tab_navigation::TabGroup;
use bevy::input_focus::{AutoFocus, FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;

use super::MenuButton;
use super::controls::Rebinding;
use super::widgets::{HINT_COLOR, label, menu_button, small_button};
use crate::app_state::AppState;
use crate::display::{
    DisplaySettings, DisplayToggle, MAX_FOV_DEGREES, MIN_FOV_DEGREES, ToggleDisplay, fov_label,
    toggle_label,
};
use crate::ui::OverlayMenu;

/// How wide the column of setting names is, in pixels.
const NAME_COLUMN_WIDTH: f32 = 250.0;
/// Hint shown under the display controls.
const HINT: &str = "F11 toggles fullscreen at any time.";

/// Display overlay screen, `F11` fullscreen shortcut, and disk persistence of display settings.
pub(super) struct DisplayMenuPlugin;

impl Plugin for DisplayMenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (close_display_on_escape, update_display_controls)
                    .run_if(any_with_component::<DisplayScreen>),
                toggle_fullscreen_on_f11.run_if(not(resource_exists::<Rebinding>)),
                save_display_settings.run_if(
                    resource_exists::<DisplaySettings>
                        .and_then(resource_changed::<DisplaySettings>)
                        .and_then(not(resource_added::<DisplaySettings>)),
                ),
            ),
        );
    }
}

/// Remember changed display settings for the next launch. Separate from changing them, so tests
/// never write to the developer's settings file.
fn save_display_settings(settings: Res<DisplaySettings>) {
    settings.save();
}

/// The Display screen overlay.
#[derive(Component)]
#[require(OverlayMenu)]
pub struct DisplayScreen;

/// A toggle button showing `"On"` or `"Off"` for one [`DisplayToggle`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayToggleButton(pub DisplayToggle);

/// Shows the current 3D vertical field of view on the Display screen.
#[derive(Component, Debug, Clone, Copy)]
pub struct FovValueText;

/// Shows the current software FPS cap on the Display screen.
#[derive(Component, Debug, Clone, Copy)]
pub struct FpsCapValueText;

/// Command: show the Display screen over the current menu, unless it's already open.
#[derive(Debug, Clone, Copy)]
pub struct OpenDisplay;

impl Command for OpenDisplay {
    type Out = ();

    fn apply(self, world: &mut World) {
        let open = world
            .query_filtered::<(), With<DisplayScreen>>()
            .iter(world)
            .next()
            .is_some();
        if open {
            return;
        }
        debug!("Opening the display screen");
        // Despawn when leaving whichever top-level state opened this screen (MainMenu or InSession).
        let state = world
            .get_resource::<State<AppState>>()
            .map_or(AppState::MainMenu, |state| *state.get());
        world
            .spawn((
                DisplayScreen,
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
                    row_gap: px(12),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.05, 0.07, 0.12, 0.96)),
            ))
            .with_children(|screen| {
                screen.spawn(label("Display", 48.0, Color::WHITE));

                spawn_toggle_row(screen, DisplayToggle::ShowFps, true);
                spawn_toggle_row(screen, DisplayToggle::Fullscreen, false);
                spawn_toggle_row(screen, DisplayToggle::Vsync, false);

                // Software FPS cap stepper: `-` (48) + gap (12) + value (80) + gap (12) + `+` (48)
                // = 200 px, matching the width of every toggle button above and below.
                screen
                    .spawn(Node {
                        column_gap: px(12),
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|row| {
                        row.spawn((
                            label("FPS cap", 24.0, HINT_COLOR),
                            Node {
                                width: px(NAME_COLUMN_WIDTH),
                                ..default()
                            },
                        ));
                        row.spawn(small_button(MenuButton::ChangeFpsCap(-1), "-"));
                        row.spawn((
                            Node {
                                min_width: px(80),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            children![(
                                FpsCapValueText,
                                label("", 16.0, Color::WHITE),
                                TextLayout::no_wrap(),
                            )],
                        ));
                        row.spawn(small_button(MenuButton::ChangeFpsCap(1), "+"));
                    });

                // 3D vertical FOV stepper: `-` (48) + gap (12) + value (80) + gap (12) + `+` (48)
                // = 200 px, matching the width of every toggle button above and below.
                screen
                    .spawn(Node {
                        column_gap: px(12),
                        align_items: AlignItems::Center,
                        ..default()
                    })
                    .with_children(|row| {
                        row.spawn((
                            label("3D Field of view", 24.0, HINT_COLOR),
                            Node {
                                width: px(NAME_COLUMN_WIDTH),
                                ..default()
                            },
                        ));
                        row.spawn(small_button(MenuButton::ChangeFov(-1), "-"));
                        row.spawn((
                            Node {
                                min_width: px(80),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            children![(
                                FovValueText,
                                label("", 24.0, Color::WHITE),
                                TextLayout::no_wrap(),
                            )],
                        ));
                        row.spawn(small_button(MenuButton::ChangeFov(1), "+"));
                    });

                spawn_toggle_row(screen, DisplayToggle::Shadows, false);
                spawn_toggle_row(screen, DisplayToggle::Glow, false);
                spawn_toggle_row(screen, DisplayToggle::HighQuality, false);

                screen.spawn(label(HINT, 16.0, HINT_COLOR));
                screen
                    .spawn(Node {
                        column_gap: px(12),
                        ..default()
                    })
                    .with_children(|buttons| {
                        buttons.spawn(menu_button(MenuButton::ResetDisplay, "Defaults"));
                        buttons.spawn(menu_button(MenuButton::CloseDisplay, "Back"));
                    });
            });
    }
}

fn spawn_toggle_row(screen: &mut ChildSpawner, toggle: DisplayToggle, auto_focus: bool) {
    screen
        .spawn(Node {
            column_gap: px(12),
            align_items: AlignItems::Center,
            ..default()
        })
        .with_children(|row| {
            row.spawn((
                label(toggle.name(), 24.0, HINT_COLOR),
                Node {
                    width: px(NAME_COLUMN_WIDTH),
                    ..default()
                },
            ));
            let mut button = row.spawn((
                DisplayToggleButton(toggle),
                menu_button(MenuButton::ToggleDisplay(toggle), ""),
            ));
            if auto_focus {
                button.insert(AutoFocus);
            }
        });
}

/// Command: close the Display screen, and give keyboard focus back to the Display button.
#[derive(Debug, Clone, Copy)]
pub struct CloseDisplay;

impl Command for CloseDisplay {
    type Out = ();

    fn apply(self, world: &mut World) {
        let screens: Vec<Entity> = world
            .query_filtered::<Entity, With<DisplayScreen>>()
            .iter(world)
            .collect();
        if screens.is_empty() {
            return;
        }
        for screen in screens {
            world.despawn(screen);
        }
        debug!("Closed the display screen");
        let button = world
            .query::<(Entity, &MenuButton)>()
            .iter(world)
            .find(|(_, button)| **button == MenuButton::Display)
            .map(|(entity, _)| entity);
        if let (Some(button), Some(mut focus)) = (button, world.get_resource_mut::<InputFocus>()) {
            focus.set(button, FocusCause::Navigated);
        }
    }
}

type FovTextQuery<'w, 's> =
    Query<'w, 's, &'static mut Text, (With<FovValueText>, Without<FpsCapValueText>)>;
type FpsCapTextQuery<'w, 's> =
    Query<'w, 's, &'static mut Text, (With<FpsCapValueText>, Without<FovValueText>)>;
type ButtonTextQuery<'w, 's> =
    Query<'w, 's, &'static mut Text, (Without<FovValueText>, Without<FpsCapValueText>)>;

/// Keep every toggle caption, the FOV and FPS cap readouts, and their `-`/`+` limit states in sync
/// with [`DisplaySettings`].
pub(super) fn update_display_controls(
    settings: Option<Res<DisplaySettings>>,
    toggles: Query<(&DisplayToggleButton, &Children)>,
    mut fov_texts: FovTextQuery,
    mut fps_cap_texts: FpsCapTextQuery,
    mut button_texts: ButtonTextQuery,
    buttons: Query<(Entity, &MenuButton, Has<InteractionDisabled>)>,
    mut commands: Commands,
) {
    let settings = settings.map(|settings| *settings).unwrap_or_default();
    for (DisplayToggleButton(toggle), children) in &toggles {
        let shown = toggle_label(settings.get_toggle(*toggle));
        for child in children.iter() {
            if let Ok(mut text) = button_texts.get_mut(child)
                && text.0 != shown
            {
                text.0 = shown.to_string();
            }
        }
    }
    let fov_shown = fov_label(settings.fov_degrees);
    for mut text in &mut fov_texts {
        if text.0 != fov_shown {
            text.0.clone_from(&fov_shown);
        }
    }
    let fps_cap_shown = settings.fps_cap.label();
    for mut text in &mut fps_cap_texts {
        if text.0 != fps_cap_shown {
            text.0 = fps_cap_shown.to_string();
        }
    }
    for (entity, button, disabled) in &buttons {
        let at_limit = match *button {
            MenuButton::ChangeFov(steps) => {
                (steps < 0 && settings.fov_degrees <= MIN_FOV_DEGREES)
                    || (steps > 0 && settings.fov_degrees >= MAX_FOV_DEGREES)
            }
            MenuButton::ChangeFpsCap(steps) => {
                (steps < 0 && settings.fps_cap.is_min()) || (steps > 0 && settings.fps_cap.is_max())
            }
            _ => continue,
        };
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
}

/// `Esc` or gamepad `B` closes the Display screen.
pub(super) fn close_display_on_escape(
    keys: Res<ButtonInput<KeyCode>>,
    gamepads: Query<&Gamepad>,
    mut commands: Commands,
) {
    let close = keys.just_pressed(KeyCode::Escape)
        || gamepads
            .iter()
            .any(|gamepad| gamepad.just_pressed(GamepadButton::East));
    if close {
        commands.queue(CloseDisplay);
    }
}

/// `F11` toggles borderless fullscreen from anywhere in the game (except while rebinding a key).
pub(super) fn toggle_fullscreen_on_f11(keys: Res<ButtonInput<KeyCode>>, mut commands: Commands) {
    if keys.just_pressed(KeyCode::F11) {
        commands.queue(ToggleDisplay(DisplayToggle::Fullscreen));
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::system::RunSystemOnce;
    use bevy::input_focus::InputFocus;
    use bevy::prelude::*;
    use bevy::ui::InteractionDisabled;

    use super::{
        CloseDisplay, DisplayScreen, DisplayToggleButton, FovValueText, FpsCapValueText,
        OpenDisplay, toggle_fullscreen_on_f11, update_display_controls,
    };
    use crate::display::{
        DisplaySettings, DisplayToggle, FpsCap, MAX_FOV_DEGREES, MIN_FOV_DEGREES,
    };
    use crate::menu::MenuButton;

    fn screens(world: &mut World) -> usize {
        world
            .query_filtered::<(), With<DisplayScreen>>()
            .iter(world)
            .count()
    }

    #[test]
    fn opens_once_closes_and_restores_focus() {
        let mut world = World::new();
        world.init_resource::<DisplaySettings>();
        world.init_resource::<InputFocus>();
        let display_button = world.spawn(MenuButton::Display).id();

        world.commands().queue(OpenDisplay);
        world.commands().queue(OpenDisplay);
        world.flush();
        assert_eq!(screens(&mut world), 1);

        world.commands().queue(CloseDisplay);
        world.flush();
        assert_eq!(screens(&mut world), 0);
        assert_eq!(world.resource::<InputFocus>().get(), Some(display_button));
    }

    #[test]
    fn shows_every_setting_and_disables_fov_buttons_at_limits() {
        let mut world = World::new();
        world.insert_resource(DisplaySettings {
            fullscreen: true,
            vsync: false,
            fps_cap: FpsCap::Uncapped,
            show_fps: true,
            fov_degrees: MIN_FOV_DEGREES,
            shadows: false,
            glow: true,
            high_quality: true,
        });
        world.commands().queue(OpenDisplay);
        world.flush();
        world.run_system_once(update_display_controls).unwrap();

        let toggle_text = |world: &mut World, target: DisplayToggle| {
            let child = world
                .query::<(&DisplayToggleButton, &Children)>()
                .iter(world)
                .find(|(DisplayToggleButton(t), _)| *t == target)
                .map(|(_, children)| children[0])
                .unwrap();
            world.get::<Text>(child).unwrap().0.clone()
        };
        assert_eq!(toggle_text(&mut world, DisplayToggle::ShowFps), "On");
        assert_eq!(toggle_text(&mut world, DisplayToggle::Fullscreen), "On");
        assert_eq!(toggle_text(&mut world, DisplayToggle::Vsync), "Off");
        assert_eq!(toggle_text(&mut world, DisplayToggle::Shadows), "Off");
        assert_eq!(toggle_text(&mut world, DisplayToggle::Glow), "On");
        assert_eq!(toggle_text(&mut world, DisplayToggle::HighQuality), "On");

        let fov = world
            .query_filtered::<&Text, With<FovValueText>>()
            .single(&world)
            .unwrap()
            .0
            .clone();
        assert_eq!(fov, format!("{MIN_FOV_DEGREES}°"));

        let is_disabled = |world: &mut World, target: MenuButton| {
            world
                .query::<(&MenuButton, Has<InteractionDisabled>)>()
                .iter(world)
                .find(|(button, _)| **button == target)
                .map(|(_, disabled)| disabled)
                .unwrap()
        };
        assert!(is_disabled(&mut world, MenuButton::ChangeFov(-1)));
        assert!(!is_disabled(&mut world, MenuButton::ChangeFov(1)));
        assert!(is_disabled(&mut world, MenuButton::ChangeFpsCap(-1)));
        assert!(!is_disabled(&mut world, MenuButton::ChangeFpsCap(1)));

        let fps_cap = world
            .query_filtered::<&Text, With<FpsCapValueText>>()
            .single(&world)
            .unwrap()
            .0
            .clone();
        assert_eq!(fps_cap, "Uncapped");

        world.resource_mut::<DisplaySettings>().fov_degrees = MAX_FOV_DEGREES;
        world.resource_mut::<DisplaySettings>().fps_cap = FpsCap::Fps240;
        world.run_system_once(update_display_controls).unwrap();
        assert!(!is_disabled(&mut world, MenuButton::ChangeFov(-1)));
        assert!(is_disabled(&mut world, MenuButton::ChangeFov(1)));
        assert!(!is_disabled(&mut world, MenuButton::ChangeFpsCap(-1)));
        assert!(is_disabled(&mut world, MenuButton::ChangeFpsCap(1)));
    }

    #[test]
    fn f11_toggles_fullscreen() {
        let mut world = World::new();
        world.init_resource::<DisplaySettings>();
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::F11);
        world.insert_resource(keys);

        world.run_system_once(toggle_fullscreen_on_f11).unwrap();
        assert!(world.resource::<DisplaySettings>().fullscreen);
    }
}
