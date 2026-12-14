mod between_games;
mod card_focus;
mod card_help;
mod controls;
mod equipment;
mod field;
mod glb_bundle;
mod harbor;
mod hit_route;
mod manager;
mod market;
mod market_transfer;
mod pins;
mod play_motion;
mod press_box;
mod revenue;
mod score_ribbon;
#[cfg(test)]
mod score_ribbon_regulation_tests;
#[cfg(test)]
mod score_ribbon_settlement_tests;
#[cfg(test)]
mod score_ribbon_test_helpers;
mod shelves;
mod shuffle;
mod stage;
#[cfg(test)]
mod test_support;
mod ticket;
mod world_series;

pub use manager::{ManagerConfig, ManagerLaunch};

use baseball_highlights_unfolded::{
    CardId, Game, GloveReview, Seat,
    assets::{Collection, display_face_id},
};
use bevy::{
    input::InputSystems, input_focus::InputFocusSystems, prelude::*, time::TimeUpdateStrategy,
    ui::UiSystems,
};
use std::{collections::HashMap, time::Duration};
use unfolded_tabletop::{
    camera::{TableCameraPlugin, TableCameraSystems},
    capture,
    label_anchor::LabelAnchorPlugin,
    seat::start::{self, Start},
};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 800;
const HEADER: f32 = 56.;
const FIELD: f32 = 132.;

#[derive(Resource)]
struct Session {
    game: Game,
    seat: Seat,
}

#[derive(Resource)]
pub struct Art {
    faces: HashMap<CardId, image::DynamicImage>,
    back: image::DynamicImage,
    buy_park: image::DynamicImage,
    pennant: image::DynamicImage,
    card_symbols: [image::DynamicImage; 4],
    autograph: image::DynamicImage,
    transfer_card: image::DynamicImage,
}

impl Art {
    pub fn load(
        collection: &Collection,
        review: Option<GloveReview>,
        full_market: bool,
    ) -> Result<Self, String> {
        let faces = match review {
            Some(fixture) => collection.glove_review_faces(fixture)?,
            None if full_market => collection.complete_market_faces()?,
            None => collection.expert_series_faces()?,
        };
        let park = |bytes| {
            image::load_from_memory(bytes).map_err(|error| format!("Press Box study: {error}"))
        };
        Ok(Self {
            faces,
            back: collection.back()?,
            buy_park: park(include_bytes!("../../art/manager-review/park-0.png"))?,
            pennant: park(include_bytes!("../../art/manager-review/match/pennant.png"))?,
            card_symbols: [
                park(include_bytes!(
                    "../../art/manager-review/symbols/print-S.png"
                ))?,
                park(include_bytes!(
                    "../../art/manager-review/symbols/print-A.png"
                ))?,
                park(include_bytes!(
                    "../../art/manager-review/symbols/print-F.png"
                ))?,
                park(include_bytes!(
                    "../../art/manager-review/symbols/print-PH.png"
                ))?,
            ],
            autograph: park(include_bytes!(
                "../../art/manager-review/signing/autograph.png"
            ))?,
            transfer_card: park(include_bytes!(
                "../../art/manager-review/between-games/transfer-card.png"
            ))?,
        })
    }
}

#[cfg_attr(test, derive(Default))]
#[derive(Resource, Clone)]
struct Prints {
    faces: HashMap<CardId, Handle<Image>>,
    back: Handle<Image>,
    buy_park: Handle<Image>,
    pennant: Handle<Image>,
    card_symbols: [Handle<Image>; 4],
    autograph: Handle<Image>,
    transfer_card: Handle<Image>,
    score_ribbon: Handle<Image>,
}

impl Prints {
    fn front(&self, identity: CardId) -> Handle<Image> {
        self.faces[&display_face_id(&self.faces, identity)].clone()
    }
}

fn assets_ready(
    park: Res<harbor::Park>,
    pins: Option<Res<pins::Pins>>,
    shelves: Option<Res<shelves::Shelves>>,
    equipment: Option<Res<equipment::Equipment>>,
) -> bool {
    harbor::ready(park)
        && pins::ready(pins)
        && shelves::ready(shelves)
        && equipment::ready(equipment)
}

fn install(app: &mut App, game: Game, seat: Seat, art: Art) {
    harbor::load(app);
    pins::load(app);
    shelves::load(app);
    equipment::load(app);
    let mut images = app.world_mut().resource_mut::<Assets<Image>>();
    let score_ribbon = images.add(score_ribbon::build_frame_image());
    let mut texture =
        |image: image::DynamicImage| images.add(Image::from_dynamic(image, true, default()));
    let prints = Prints {
        back: texture(art.back),
        buy_park: texture(art.buy_park),
        pennant: texture(art.pennant),
        card_symbols: art.card_symbols.map(&mut texture),
        autograph: texture(art.autograph),
        transfer_card: texture(art.transfer_card),
        score_ribbon,
        faces: art
            .faces
            .into_iter()
            .map(|(id, image)| (id, texture(image)))
            .collect(),
    };
    let play_playback = play_motion::Playback::new(&game, seat);
    let interface = controls::Interface::opening(&game.observe(seat));
    app.add_plugins((MeshPickingPlugin, LabelAnchorPlugin))
        .add_plugins(TableCameraPlugin::<()>::default())
        .insert_resource(prints)
        .insert_resource(Session { game, seat })
        .insert_resource(play_playback)
        .insert_resource(interface)
        .init_resource::<card_focus::Interaction>()
        .init_resource::<market_transfer::Playback>()
        .init_resource::<press_box::PressBoxUi>()
        .insert_resource(stage::field_orbit())
        .add_systems(Startup, (camera, stage::setup))
        .add_systems(
            PreUpdate,
            (
                press_box::keyboard
                    .after(InputSystems)
                    .before(InputFocusSystems::Dispatch),
                shelves::pick_discs
                    .in_set(bevy::picking::PickingSystems::Backend)
                    .run_if(assets_ready),
            ),
        )
        .add_systems(
            Update,
            (
                stage::ignore_backdrop_picking,
                play_motion::advance,
                controls::draw,
                stage::draw,
                play_motion::draw,
                play_motion::animate,
                play_motion::status,
                score_ribbon::sync,
                shelves::sync_hover,
                card_focus::interact,
                revenue::present,
                market::present,
                market_transfer::draw,
                market_transfer::animate,
                field::hand::present,
                field::glove::present,
                pins::present_ticket,
                shelves::present,
                controls::hover,
            )
                .chain()
                .run_if(assets_ready),
        )
        .add_systems(
            Update,
            (
                (manager::poll, press_box::sync)
                    .chain()
                    .after(stage::ignore_backdrop_picking)
                    .before(play_motion::advance)
                    .run_if(assets_ready),
                press_box::draw
                    .after(controls::draw)
                    .before(stage::draw)
                    .run_if(assets_ready),
                stage::camera_facts
                    .after(press_box::draw)
                    .before(TableCameraSystems),
            ),
        )
        .add_systems(
            PostUpdate,
            (
                stage::viewport.before(bevy::camera::CameraUpdateSystems),
                pins::place_ticket
                    .after(TransformSystems::Propagate)
                    .after(bevy::camera::CameraUpdateSystems)
                    .before(UiSystems::Layout),
                press_box::sync_scroll.after(UiSystems::Layout),
            ),
        );
}

fn camera(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        Camera {
            order: 1,
            clear_color: ClearColorConfig::None,
            ..default()
        },
    ));
}

fn open_manager_launch(
    game: &Game,
    seat: Seat,
    mut launch: ManagerLaunch,
) -> Result<(manager::ManagerRuntime, manager::ManagerWakerSlot, String), String> {
    let (runtime, waker_slot) =
        manager::ManagerRuntime::open_deferred(game, seat, launch.config.clone())?;
    launch.config.binding = runtime.binding().clone();
    let banner = (launch.format_banner)(&launch.config);
    Ok((runtime, waker_slot, banner))
}

#[cfg(test)]
pub(crate) fn open_manager_banner_for_test(
    game: &Game,
    seat: Seat,
    launch: ManagerLaunch,
) -> Result<String, String> {
    let (_runtime, _slot, banner) = open_manager_launch(game, seat, launch)?;
    Ok(banner)
}

pub fn run(
    game: Game,
    seat: Seat,
    art: Art,
    manager_launch: Option<ManagerLaunch>,
) -> Result<(), String> {
    let opened_manager = match manager_launch {
        Some(launch) => {
            let (runtime, waker_slot, banner) = open_manager_launch(&game, seat, launch)?;
            println!("{banner}");
            Some((runtime, waker_slot))
        }
        None => None,
    };
    let mut app = App::new();
    let title = if game.glove_review().is_some() {
        "Baseball Highlights / Glove Review"
    } else if game.is_game_one_origin() {
        "Baseball Highlights / Expert Game 1"
    } else {
        "Baseball Highlights / Expert Buy Round"
    };
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window {
            title: title.into(),
            resolution: (WIDTH, HEIGHT).into(),
            resize_constraints: WindowResizeConstraints {
                min_width: 1080.,
                min_height: 720.,
                ..default()
            },
            ..default()
        }),
        ..default()
    }));
    app.insert_resource(shuffle::Playback::new(&game, seat));
    install(&mut app, game, seat, art);
    if let Some((runtime, waker_slot)) = opened_manager {
        app.insert_resource(runtime)
            .insert_resource(waker_slot)
            .add_systems(Startup, manager::attach_window_waker);
    }
    app.add_systems(Startup, shuffle::setup);
    app.add_systems(
        Last,
        (
            harbor::report_failure,
            pins::report_failure,
            shelves::report_failure,
            equipment::report_failure,
        ),
    );
    app.add_systems(
        Update,
        (
            (controls::refresh, shuffle::advance)
                .chain()
                .run_if(assets_ready)
                .before(play_motion::advance),
            (shuffle::draw, shuffle::animate, shuffle::status)
                .chain()
                .run_if(assets_ready)
                .after(controls::draw),
            controls::accessibility
                .after(stage::draw)
                .before(card_focus::interact),
        ),
    );
    app.add_systems(
        PostUpdate,
        controls::accessibility_focus.before(InputFocusSystems::FocusChangeEvents),
    );
    match app.run() {
        AppExit::Success => Ok(()),
        AppExit::Error(code) => Err(format!("The tabletop closed with status {code}.")),
    }
}

const START: Start = Start::new("BASEBALL_AGENT_SEAT_DETACHED", |_, limit| {
    format!(
        "The Baseball table did not admit the seat within {} seconds.",
        limit.as_secs()
    )
});

pub fn serve(game: Game, seat: Seat, art: Art) -> Result<(), String> {
    START.run(None, || {
        let mut app = App::new();
        app.add_plugins(capture::windowless(DefaultPlugins))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
        install(&mut app, game, seat, art);
        capture::install::<Camera2d>(&mut app, UVec2::new(WIDTH, HEIGHT));
        Ok(start::Table::new(app, controls::AgentTable))
    })
}
