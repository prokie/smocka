//! The bars in the middle of Mimic's screen (see [`picture`](super::picture)), on one timeline
//! per round that starts with the stage: the clip's bars come after a [`MimicRound::lead_in`] of
//! quiet, and a playhead moves along as it plays. While recording, this player's bars grow under
//! the playhead as they make the sound, so they can see whether they're keeping time with the
//! clip. Each attempt's bars are drawn as it plays back, and after the round, this player's own
//! attempt stays drawn over the clip.

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use lightyear::prelude::*;

use super::config::CLIPS;
use super::picture::{
    BAR_SECS, Bars, CLIP_COLOR, Layer, LiveBars, PANEL_HEIGHT, PANEL_WIDTH, draw,
};
use super::round::{HeardAttempts, MimicRound, MimicStage, load_clip};
use super::visuals::StageView;
use super::voice::VoiceInput;
use crate::minigames::outcome::Participants;
use crate::players::{Player, local_peer_id, player_color};

/// The UI node showing the bars.
#[derive(Component)]
pub(super) struct PanelNode;

/// What the bars show, and what's been worked out to draw them.
#[derive(Resource)]
pub(super) struct Panel {
    image: Handle<Image>,
    /// The clip shown (an index into [`CLIPS`]), and its bars, if it could be read.
    clip: Option<(usize, Option<Bars>)>,
    /// Attempts turned into bars so far: round, player, and the bars.
    attempts: Vec<(u32, PeerId, Bars)>,
    /// This player's recording, turned into bars as it's made, and the
    /// [`MimicRound::step`] it's for.
    live: Option<(u32, LiveBars)>,
    /// What was drawn last, so it's drawn again only when that changes.
    drawn: Option<Drawn>,
}

impl Panel {
    /// `player`'s attempt in round `round` as bars, once it's been worked out (while it plays).
    pub(super) fn attempt_bars(&self, round: u32, player: PeerId) -> Option<&Bars> {
        self.attempts
            .iter()
            .find(|(r, id, _)| *r == round && *id == player)
            .map(|(_, _, bars)| bars)
    }
}

/// What the bars were drawn from.
#[derive(Debug, Clone, PartialEq)]
struct Drawn {
    step: u32,
    clip: usize,
    /// The playhead's pixel column.
    playhead: Option<u32>,
    /// How many bars of each layer were drawn.
    counts: Vec<usize>,
}

/// The panel's resource, and the UI node to show it in, hidden until there's a clip.
pub(super) fn new_panel(images: &mut Assets<Image>) -> (Panel, impl Bundle) {
    let image = images.add(Image::new_fill(
        Extent3d {
            width: PANEL_WIDTH,
            height: PANEL_HEIGHT,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        &[16, 12, 30, 255],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ));
    let node = (
        PanelNode,
        ImageNode::new(image.clone()),
        Node {
            width: px(PANEL_WIDTH),
            height: px(PANEL_HEIGHT),
            display: Display::None,
            border_radius: BorderRadius::all(px(6)),
            ..default()
        },
    );
    let panel = Panel {
        image,
        clip: None,
        attempts: Vec::new(),
        live: None,
        drawn: None,
    };
    (panel, node)
}

/// A player colour as the picture's RGB.
fn rgb(color: Color) -> [u8; 3] {
    let color = color.to_srgba();
    [color.red, color.green, color.blue].map(|value| (value * 255.0).round() as u8)
}

/// How many bars have played `secs` into a sound.
pub(super) fn bars_played(secs: f32) -> usize {
    (secs.max(0.0) / BAR_SECS) as usize
}

/// How many seconds the bars span this round: the lead-in, then the clip or the recording time,
/// whichever is longer.
pub fn span(round: &MimicRound) -> f32 {
    round.lead_in + round.clip_secs.max(round.record_secs)
}

/// This player, if they're playing.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct Me<'w, 's> {
    participants: Single<'w, 's, &'static Participants>,
    local: Query<'w, 's, &'static LocalId, (With<Client>, With<Connected>)>,
    players: Query<'w, 's, &'static Player>,
}

impl Me<'_, '_> {
    /// This player's id and colour, if they're playing.
    fn playing(&self) -> Option<(PeerId, [u8; 3])> {
        let me = local_peer_id(&self.local)?;
        if !self.participants.contains(me) {
            return None;
        }
        let color = self
            .players
            .iter()
            .find(|player| player.id == me)
            .map_or([255; 3], |player| rgb(player.color()));
        Some((me, color))
    }
}

/// The sounds the bars are made from: this player's recording, and the attempts heard.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct Recordings<'w> {
    voice: Option<Res<'w, VoiceInput>>,
    heard: Res<'w, HeardAttempts>,
}

/// Work out what the bars show now, and draw them if that changed.
pub(super) fn update_panel(
    round: Option<Single<&MimicRound>>,
    me: Me,
    recordings: Recordings,
    view: Res<StageView>,
    mut panel: ResMut<Panel>,
    mut images: ResMut<Assets<Image>>,
    mut node: Single<&mut Node, With<PanelNode>>,
) {
    let Some(round) = round else {
        return;
    };
    if panel.clip.as_ref().map(|(index, _)| *index) != Some(round.clip) {
        let bars = CLIPS.get(round.clip).and_then(|clip| {
            load_clip(clip)
                .inspect_err(|err| warn!("Can't draw Mimic clip {}: {err}", clip.name))
                .ok()
                .map(|samples| Bars::of(&samples))
        });
        panel.clip = Some((round.clip, bars));
        panel.drawn = None;
    }
    let shown = panel.clip.as_ref().is_some_and(|(_, bars)| bars.is_some());
    let display = if shown { Display::Flex } else { Display::None };
    if node.display != display {
        node.display = display;
    }
    if !shown {
        return;
    }
    let playing = me.playing();

    // This player's recording, turned into bars as it comes in.
    if round.stage == MimicStage::Record
        && playing.is_some()
        && let Some(voice) = recordings.voice.as_deref()
    {
        if panel
            .live
            .as_ref()
            .is_some_and(|(step, _)| *step != round.step)
        {
            panel.live = None;
        }
        let from = panel.live.as_ref().map_or(0, |(_, live)| live.len());
        if let Some(chunk) = voice.0.peek(from) {
            let live = panel
                .live
                .get_or_insert_with(|| (round.step, LiveBars::new(chunk.rate)));
            if live.1.rate() == chunk.rate {
                live.1.push(&chunk.samples);
            }
        }
    }

    // Turn the attempts this stage shows into bars, once each.
    let wanted: Vec<PeerId> = match round.stage {
        MimicStage::Attempt(index) => round
            .scores
            .get(index)
            .map(|s| s.player)
            .into_iter()
            .collect(),
        MimicStage::Summary => playing.map(|(me, _)| me).into_iter().collect(),
        _ => Vec::new(),
    };
    for player in wanted {
        let known = panel
            .attempts
            .iter()
            .any(|(r, id, _)| *r == round.round && *id == player);
        if !known && let Some(voice) = recordings.heard.get(round.round, player) {
            let bars = Bars::of(&voice.decode());
            panel.attempts.push((round.round, player, bars));
        }
    }

    let panel = &mut *panel;
    let Some((clip, Some(clip_bars))) = panel.clip.as_ref() else {
        return;
    };
    let live = panel.live.as_ref().map(|(_, live)| live.bars());
    let attempt = |player: PeerId| {
        panel
            .attempts
            .iter()
            .find(|(r, id, _)| *r == round.round && *id == player)
            .map(|(_, _, bars)| bars)
    };
    let mut layers = vec![Layer {
        bars: clip_bars,
        start: round.lead_in,
        color: CLIP_COLOR,
        count: usize::MAX,
        clip: true,
    }];
    let mut playhead = None;
    match round.stage {
        MimicStage::Listen(_) | MimicStage::Original => {
            if view.elapsed < round.lead_in + round.clip_secs {
                playhead = Some(view.elapsed);
            }
        }
        MimicStage::Ready => {}
        MimicStage::Record | MimicStage::Collect => {
            if let (Some((_, color)), Some(live)) = (playing, live.as_ref()) {
                layers.push(Layer {
                    bars: live,
                    start: round.lead_in,
                    color,
                    count: usize::MAX,
                    clip: false,
                });
            }
            if round.stage == MimicStage::Record {
                playhead = Some(view.elapsed);
            }
        }
        MimicStage::Attempt(index) => {
            if let Some(score) = round.scores.get(index)
                && let Some(bars) = attempt(score.player)
            {
                let count = if view.revealed {
                    usize::MAX
                } else {
                    playhead = Some(view.elapsed);
                    bars_played(view.elapsed)
                };
                layers.push(Layer {
                    bars,
                    start: 0.0,
                    color: rgb(player_color(score.color)),
                    count,
                    clip: false,
                });
            }
        }
        MimicStage::Summary => {
            if let Some((me, color)) = playing
                && let Some(bars) = attempt(me)
            {
                layers.push(Layer {
                    bars,
                    start: 0.0,
                    color,
                    count: usize::MAX,
                    clip: false,
                });
            }
        }
    }
    let span = span(&round);
    let playhead = playhead.filter(|secs| (0.0..span).contains(secs));
    let drawn = Drawn {
        step: round.step,
        clip: *clip,
        playhead: playhead.map(|secs| (secs / span * PANEL_WIDTH as f32) as u32),
        counts: layers
            .iter()
            .map(|layer| layer.count.min(layer.bars.0.len()))
            .collect(),
    };
    if panel.drawn.as_ref() == Some(&drawn) {
        return;
    }
    if let Some(mut image) = images.get_mut(&panel.image)
        && let Some(pixels) = image.data.as_mut()
    {
        draw(&layers, span, playhead, pixels);
    }
    panel.drawn = Some(drawn);
}

#[cfg(test)]
mod tests {
    use bevy::prelude::Color;

    use super::{bars_played, rgb};
    use crate::minigames::mimic::picture::BAR_SECS;

    #[test]
    fn an_attempt_is_drawn_as_far_as_it_has_played() {
        assert_eq!(bars_played(0.0), 0);
        assert_eq!(bars_played(3.5 * BAR_SECS), 3);
        assert_eq!(bars_played(-1.0), 0);
    }

    #[test]
    fn player_colours_turn_into_bytes() {
        assert_eq!(rgb(Color::srgb(1.0, 0.0, 0.5)), [255, 0, 128]);
    }
}
