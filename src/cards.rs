use serde::{Deserialize, Serialize};
use std::{fmt, str::FromStr};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct CardId(u8);

impl CardId {
    pub(crate) const ORIGINAL_FREE_AGENTS: std::ops::RangeInclusive<u8> = 61..=120;

    pub(crate) const fn original(serial: u8) -> Self {
        Self(serial)
    }

    pub const fn serial(self) -> u8 {
        self.0
    }

    /// Identity supplying the printed gameplay fields for this card.
    pub fn printed_face(self) -> Self {
        Self(match self.0 {
            3 => 4,
            9 => 10,
            19 => 18,
            24 => 25,
            34 => 33,
            39 => 40,
            48 => 49,
            55 => 54,
            serial => serial,
        })
    }
}

impl FromStr for CardId {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let number = text.get(3..).and_then(|value| value.parse::<u8>().ok());
        if let Some(serial @ 1..=120) = number {
            let identity = Self(serial);
            if identity.to_string() == text {
                return Ok(identity);
            }
        }
        Err("Expected an original starter or Free Agent identity")
    }
}

impl TryFrom<String> for CardId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<CardId> for String {
    fn from(value: CardId) -> Self {
        value.to_string()
    }
}

impl fmt::Display for CardId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = if self.0 <= 60 { "ST" } else { "FA" };
        write!(formatter, "{prefix}-{:03}", self.0)
    }
}

/// The logical identity is separate from the physical instance and printed face.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Card {
    pub identity: CardId,
    pub instance: u8,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerType {
    Natural,
    Robot,
    Cyborg,
}

impl PlayerType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Natural => "Natural",
            Self::Robot => "Robot",
            Self::Cyborg => "Cyborg",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Player {
    pub card: Card,
    pub printed_face: CardId,
    pub name: &'static str,
    pub player_type: PlayerType,
    pub immediate_action: &'static str,
    pub threatened_hits: &'static [&'static str],
    pub revenue: u8,
    pub speed: &'static str,
    pub pinch_hitter: bool,
}

const SINGLE: &[&str] = &["Single"];
const DOUBLE: &[&str] = &["Double"];
const SINGLE_DOUBLE: &[&str] = &["Single", "Double"];
const SINGLES: &[&str] = &["Single", "Single"];
const THREE_SINGLES: &[&str] = &["Single", "Single", "Single"];
const TRIPLE: &[&str] = &["Triple"];
const HOME_RUN: &[&str] = &["Home run"];
const DOUBLE_SINGLE: &[&str] = &["Double", "Single"];
const PICK_OFF: &str = "Pick Off (remove one runner)";
const GLOVE: &str = "Glove (cancel one hit)";
const DOUBLE_PLAY: &str = "Double Play (remove up to two non-fast runners)";
const WALK: &str = "Walk (change all hits to walks)";
const FASTBALL: &str = "Fastball (cancel a Natural's hits)";
const CLUTCH_DOUBLE: &str = "Clutch (double with a runner on second or third)";
const CLUTCH_SINGLE: &str = "Clutch (single with a runner on second or third)";
const QUICK_EYE: &str = "Quick Eye (single against a Cyborg)";
const QUICK_EYE_TRIPLE: &str = "Quick Eye (triple against a Cyborg)";
const QUICK_EYE_HOME_RUN: &str = "Quick Eye (home run against a Cyborg)";
const CURVE: &str = "Curve (cancel a Robot's hits)";
const SPIT_BALL: &str = "Spit Ball (cancel a Cyborg's hits)";
const KNUCKLE_BALL: &str = "Knuckle Ball (reduce all hits by one base)";
const LEADOFF_SINGLE: &str = "Leadoff (single on your first play)";
const LEADOFF_DOUBLE: &str = "Leadoff (double on your first play)";
const STOLEN_BASE: &str = "Stolen Base (advance all average and fast runners one base)";

pub(crate) enum Immediate {
    Glove,
    Walk,
    Fastball,
    Curve,
    SpitBall,
    Knuckleball,
    Clutch(crate::Hit),
    QuickEye(crate::Hit),
    Leadoff(crate::Hit),
    StolenBase,
    RemoveRunners(crate::RunnerRemoval),
    None,
}

impl Immediate {
    pub(crate) fn defensive(self) -> Self {
        match self {
            Self::Glove
            | Self::Walk
            | Self::Fastball
            | Self::Curve
            | Self::SpitBall
            | Self::Knuckleball
            | Self::RemoveRunners(_) => self,
            Self::Clutch(_)
            | Self::QuickEye(_)
            | Self::Leadoff(_)
            | Self::StolenBase
            | Self::None => Self::None,
        }
    }
}

impl Player {
    // Printed facts for the SF and NY starters and original Free Agents.
    pub(crate) fn public(card: Card) -> Self {
        Self::describe(card).expect("the reviewed position only presents known card faces")
    }

    pub fn describe(card: Card) -> Option<Self> {
        let printed_face = card.identity.printed_face();
        let (name, revenue, immediate_action, threatened_hits) = match printed_face.serial() {
            1 | 46 => ("Rookie Natural", 0, GLOVE, SINGLE),
            2 | 47 => ("Rookie Cyborg", 2, PICK_OFF, &[][..]),
            4 | 49 => ("Rookie Natural", 2, "", SINGLE),
            5 | 50 => ("Rookie Natural", 1, GLOVE, &[][..]),
            6 | 51 => ("Rookie Cyborg", 1, WALK, &[][..]),
            8 | 53 => ("Rookie Robot", 1, "", DOUBLE),
            7 | 52 => ("Rookie Robot", 2, "", DOUBLE),
            10 | 54 => ("Rookie Robot", 1, "", SINGLES),
            11 => ("Veteran Natural", 0, CLUTCH_DOUBLE, SINGLE),
            12 => ("Veteran Cyborg", 2, FASTBALL, &[][..]),
            13 => ("Veteran Natural", 2, GLOVE, SINGLE),
            14 => ("Veteran Robot", 0, "", &["Home run"][..]),
            15 => ("Veteran Robot", 2, "", SINGLES),
            56 => ("Veteran Natural", 1, DOUBLE_PLAY, SINGLE),
            57 => ("Veteran Cyborg", 1, FASTBALL, SINGLE),
            58 => ("Veteran Robot", 2, QUICK_EYE, DOUBLE),
            59 => ("Veteran Natural", 0, "", &["Home run"][..]),
            60 => ("Veteran Robot", 2, "", &["Triple"][..]),
            61 => ("Bucky Cano", 2, DOUBLE_PLAY, SINGLES),
            62 => ("Peewee Rizzuto", 1, GLOVE, SINGLE),
            63 => ("Ichiro Matsui", 1, GLOVE, SINGLES),
            64 => ("Brooks Nettles", 1, CLUTCH_SINGLE, SINGLES),
            65 => ("Frankie Foxx", 2, GLOVE, DOUBLE),
            66 => ("Maury Aparicio", 1, DOUBLE_PLAY, SINGLE),
            67 => ("Mickey Maris", 0, GLOVE, &["Single", "Home run"][..]),
            68 => ("Babe Bench", 1, GLOVE, SINGLE_DOUBLE),
            69 => ("Mark Lopes", 3, "", SINGLES),
            70 => ("Derek Belanger", 4, DOUBLE_PLAY, &[][..]),
            71 => ("Joe Mays", 1, CLUTCH_SINGLE, DOUBLE),
            72 => ("Boog Banks", 2, GLOVE, DOUBLE),
            73 => ("Dave Trout", 3, "", TRIPLE),
            74 => ("Josh Lynn", 2, LEADOFF_SINGLE, &[][..]),
            75 => ("Ozzie Foxx", 2, DOUBLE_PLAY, SINGLE),
            76 => ("Nellie McGhee", 2, GLOVE, SINGLE),
            77 => ("Bucky Tulo", 1, GLOVE, TRIPLE),
            78 => ("Moose Giambi", 2, GLOVE, HOME_RUN),
            79 => ("Hank Hornsby", 3, LEADOFF_SINGLE, SINGLE),
            80 => ("Ty Terry", 2, CLUTCH_SINGLE, HOME_RUN),
            81 => ("Troy Jeter", 3, GLOVE, SINGLES),
            82 => ("Willie McGwire", 2, GLOVE, SINGLE_DOUBLE),
            83 => ("Barry Sosa", 1, "", &["Home run", "Home run"][..]),
            84 => ("Dizzy Drysdale", 2, SPIT_BALL, DOUBLE),
            85 => ("Hoyt Niekro", 2, KNUCKLE_BALL, SINGLE),
            86 => ("Blue Moon Odoul", 3, FASTBALL, SINGLE),
            87 => ("Satchel Seaver", 3, FASTBALL, SINGLE),
            88 => ("Juan Spahn", 2, CURVE, DOUBLE_SINGLE),
            89 => ("CC Clemens", 2, FASTBALL, TRIPLE),
            90 => ("Hideo Tanaka", 0, CURVE, THREE_SINGLES),
            91 => ("Nolan Gooden", 2, WALK, DOUBLE),
            92 => ("Daisuke Darvish", 1, CURVE, SINGLE_DOUBLE),
            93 => ("Sandy Gibson", 1, FASTBALL, HOME_RUN),
            94 => ("Yu Nomo", 3, KNUCKLE_BALL, TRIPLE),
            95 => ("Z Bat", 0, "", &["Double", "Home run"][..]),
            96 => ("Wiffle", 0, "", THREE_SINGLES),
            97 => ("Model T", 0, "", &["Single", "Double", "Double"][..]),
            98 | 101 => ("Bat 90", 1, QUICK_EYE, HOME_RUN),
            99 => ("Sonic Bat", 2, QUICK_EYE_TRIPLE, SINGLE),
            100 => ("Big Mo", 0, QUICK_EYE_HOME_RUN, SINGLES),
            102 => ("Kong 35", 1, CLUTCH_SINGLE, HOME_RUN),
            103 => ("Sprint 36", 1, STOLEN_BASE, SINGLE_DOUBLE),
            104 => ("Speedo 42", 1, STOLEN_BASE, SINGLE_DOUBLE),
            105 => ("Speedbot", 1, "", &["Single", "Triple"][..]),
            106 => ("Bat 44", 2, STOLEN_BASE, SINGLE_DOUBLE),
            107 => ("Bat 100 L", 3, "", HOME_RUN),
            108 => ("Bat 100 R", 3, "", HOME_RUN),
            109 => ("5 Tool Model", 1, CLUTCH_SINGLE, THREE_SINGLES),
            110 => ("See Ya", 0, "", &["Home run", "Home run"][..]),
            111 => ("Turtlebot TR", 2, "", SINGLES),
            112 => ("Turtlebot LG", 2, "", SINGLES),
            113 => ("Boomer 3", 0, LEADOFF_SINGLE, SINGLES),
            114 => ("Mini Motor CX", 0, STOLEN_BASE, SINGLES),
            115 => ("Mini Motor FX", 0, STOLEN_BASE, SINGLES),
            116 => ("Cy Pie", 2, LEADOFF_DOUBLE, SINGLE),
            117 => ("Max Verlander", 2, CURVE, &["Triple", "Double"][..]),
            118 => (
                "Catfish Carlton",
                1,
                SPIT_BALL,
                &["Single", "Single", "Double"][..],
            ),
            119 => ("Model SK", 2, QUICK_EYE, DOUBLE_SINGLE),
            120 => ("Model TT", 2, QUICK_EYE, DOUBLE_SINGLE),
            _ => return None,
        };
        let player_type = match printed_face.serial() {
            1 | 4 | 5 | 11 | 13 | 46 | 49 | 50 | 56 | 59 | 61..=83 | 116 => PlayerType::Natural,
            2 | 6 | 12 | 47 | 51 | 57 | 84..=94 | 117 | 118 => PlayerType::Cyborg,
            7 | 8 | 10 | 14 | 15 | 52..=54 | 58 | 60 | 95..=115 | 119 | 120 => PlayerType::Robot,
            _ => unreachable!("described cards have an audited printed player type"),
        };
        let speed = match printed_face.serial() {
            7 | 10 | 52 | 54 | 58 | 65 | 68 | 95..=98 | 100..=102 | 106 | 110 => "Slow",
            62 | 63 | 66 | 74 | 76 | 77 | 79 | 82 | 103..=105 | 109 | 113..=117 => "Fast",
            _ => "Average",
        };
        let pinch_hitter = matches!(
            printed_face.serial(),
            2 | 5 | 6 | 12 | 14 | 47 | 50 | 51 | 58 | 59 | 62 | 65 | 66
                | 70..=80 | 84..=87 | 89 | 91 | 93 | 94 | 98 | 99 | 101 | 102 | 107 | 108 | 116
        );
        Some(Self {
            card,
            printed_face,
            name,
            player_type,
            immediate_action,
            threatened_hits,
            revenue,
            speed,
            pinch_hitter,
        })
    }

    pub(crate) fn immediate(self) -> Immediate {
        match self.immediate_action {
            GLOVE => Immediate::Glove,
            WALK => Immediate::Walk,
            FASTBALL => Immediate::Fastball,
            CURVE => Immediate::Curve,
            SPIT_BALL => Immediate::SpitBall,
            KNUCKLE_BALL => Immediate::Knuckleball,
            CLUTCH_DOUBLE => Immediate::Clutch(crate::Hit::Double),
            CLUTCH_SINGLE => Immediate::Clutch(crate::Hit::Single),
            QUICK_EYE => Immediate::QuickEye(crate::Hit::Single),
            QUICK_EYE_TRIPLE => Immediate::QuickEye(crate::Hit::Triple),
            QUICK_EYE_HOME_RUN => Immediate::QuickEye(crate::Hit::HomeRun),
            LEADOFF_SINGLE => Immediate::Leadoff(crate::Hit::Single),
            LEADOFF_DOUBLE => Immediate::Leadoff(crate::Hit::Double),
            STOLEN_BASE => Immediate::StolenBase,
            PICK_OFF => Immediate::RemoveRunners(crate::RunnerRemoval::PickOff { count: 1 }),
            DOUBLE_PLAY => Immediate::RemoveRunners(crate::RunnerRemoval::DoublePlay),
            "" => Immediate::None,
            _ => unreachable!("unknown Immediate Action"),
        }
    }

    pub(crate) fn is_natural(self) -> bool {
        self.player_type == PlayerType::Natural
    }

    pub(crate) fn is_robot(self) -> bool {
        self.player_type == PlayerType::Robot
    }

    pub(crate) fn is_cyborg(self) -> bool {
        self.player_type == PlayerType::Cyborg
    }

    pub(crate) fn cost(self) -> u8 {
        match self.card.identity.serial() {
            62 | 65 | 96 | 98 | 101 | 111 | 112 | 114 | 115 => 4,
            66 | 68..=76 | 84 | 85 | 91 | 95 | 99 | 100 | 106 => 5,
            63 | 64 | 77 | 86 | 87 | 97 | 102..=105 | 107 | 108 | 119 | 120 => 6,
            61 | 67 | 78 | 81 | 89 | 92 | 93 | 110 | 113 => 7,
            79 | 80 | 82 | 88 | 90 | 94 | 116 => 8,
            83 | 118 => 9,
            109 => 10,
            117 => 11,
            _ => unreachable!("only Free Agents have a signing cost"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_described_card_has_a_known_immediate_and_drops_offensive_actions_on_save() {
        let mut described = 0usize;
        for serial in 1u8..=120 {
            let card = Card {
                identity: CardId::original(serial),
                instance: serial,
            };
            let Some(player) = Player::describe(card) else {
                continue;
            };
            described += 1;
            let immediate = player.immediate();
            match serial {
                74 | 79 | 113 => assert!(
                    matches!(immediate, Immediate::Leadoff(crate::Hit::Single)),
                    "FA-{serial:03} must be Leadoff Single"
                ),
                116 => assert!(
                    matches!(immediate, Immediate::Leadoff(crate::Hit::Double)),
                    "FA-116 must be Leadoff Double"
                ),
                103 | 104 | 106 | 114 | 115 => assert!(
                    matches!(immediate, Immediate::StolenBase),
                    "FA-{serial:03} must be Stolen Base"
                ),
                99 => assert!(
                    matches!(immediate, Immediate::QuickEye(crate::Hit::Triple)),
                    "FA-099 must be Quick Eye Triple"
                ),
                _ => {}
            }
            if matches!(
                serial,
                11 | 58
                    | 64
                    | 71
                    | 74
                    | 79
                    | 80
                    | 98
                    | 99
                    | 100
                    | 101
                    | 102
                    | 103
                    | 104
                    | 106
                    | 109
                    | 113
                    | 114
                    | 115
                    | 116
                    | 119
                    | 120
            ) {
                assert!(
                    matches!(immediate.defensive(), Immediate::None),
                    "offensive card {serial} must drop to Immediate::None on Visitor Save"
                );
            }
        }
        assert_eq!(described, 90, "30 SF/NY starters + 60 original Free Agents");
    }
}
