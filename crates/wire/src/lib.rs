//! Shared Program the Flag protocol-v2 types and wire helpers.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const PROTOCOL_VERSION: u16 = 2;
pub const INPUT_GRACE_MILLIS: u64 = 250;
pub const DEFAULT_TICK_RATE_HZ: u16 = 30;
pub const DEFAULT_UPDATE_RATE_HZ: u16 = 20;
pub const DEFAULT_MAX_INPUT_RATE_HZ: u16 = 30;
pub const DEFAULT_JAIL_LOCK_SECONDS: u16 = 5;
pub const MAX_CONFIGURED_INPUT_RATE_HZ: u16 = 60;
pub const MIN_RATE_HZ: u16 = 10;
pub const MAX_TICK_RATE_HZ: u16 = 60;
pub const MAX_UPDATE_RATE_HZ: u16 = 20;
pub const MAX_TEAMS: usize = 8;
pub const MAX_UNITS_PER_TEAM: u32 = 20;
pub const MAX_FLAGS_PER_TEAM: u16 = 4;
pub const MAX_TERRAIN_PATCHES: usize = 128;
pub const MAX_IDENTIFIER_BYTES: usize = 64;
pub const MAX_WIRE_INTEGER: u64 = 9_007_199_254_740_991;
pub const MAX_FIELD_DIMENSION: f32 = 9_000.0;

const fn default_max_input_rate_hz() -> u16 {
    DEFAULT_MAX_INPUT_RATE_HZ
}

const fn default_jail_lock_seconds() -> u16 {
    DEFAULT_JAIL_LOCK_SECONDS
}

pub type TeamId = String;
pub type UnitId = String;
pub type FlagId = String;
pub type TerrainId = String;

pub fn unit_id(team_id: &str, archetype_id: &str, ordinal: u16) -> UnitId {
    format!("{team_id}-{archetype_id}-{ordinal}")
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn center(self) -> Vec2 {
        Vec2 {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }

    pub fn contains(self, point: Vec2) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x <= self.x + self.width
            && point.y <= self.y + self.height
    }

    pub fn distance_squared_to(self, point: Vec2) -> f64 {
        let x = f64::from(point.x);
        let y = f64::from(point.y);
        let left = f64::from(self.x);
        let top = f64::from(self.y);
        let right = left + f64::from(self.width);
        let bottom = top + f64::from(self.height);
        let dx = (left - x).max(x - right).max(0.0);
        let dy = (top - y).max(y - bottom).max(0.0);
        dx * dx + dy * dy
    }

    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.width
            && self.x + self.width > other.x
            && self.y < other.y + other.height
            && self.y + self.height > other.y
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchConfig {
    pub seed: u64,
    pub tick_rate_hz: u16,
    pub update_rate_hz: u16,
    #[serde(default = "default_max_input_rate_hz")]
    pub max_input_rate_hz: u16,
    #[serde(default = "default_jail_lock_seconds")]
    pub jail_lock_seconds: u16,
    pub field: FieldConfig,
    pub flags_per_team: u16,
    pub teams: Vec<TeamConfig>,
    pub roster: Vec<UnitArchetype>,
    #[serde(default)]
    pub terrain: Vec<TerrainPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<MapDefinition>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub team_setup: BTreeMap<TeamId, TeamSetup>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldConfig {
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapDefinition {
    pub version: u16,
    pub field: FieldConfig,
    pub symmetry_axis: SymmetryAxis,
    pub flag_zone_radius: f32,
    pub home: MapHome,
    pub terrain: Vec<MapTerrainFeature>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymmetryAxis {
    Vertical,
    Horizontal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[serde(from = "SavedMapHome")]
pub struct MapHome {
    pub jail: Rect,
    pub flags: Vec<MapFlag>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SavedMapHome {
    jail: Rect,
    flags: Vec<MapFlag>,
    #[serde(default, rename = "spawnAreas")]
    _spawn_areas: serde::de::IgnoredAny,
    #[serde(default, rename = "spawns")]
    _spawns: serde::de::IgnoredAny,
}

impl From<SavedMapHome> for MapHome {
    fn from(saved: SavedMapHome) -> Self {
        Self {
            jail: saved.jail,
            flags: saved.flags,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapFlag {
    pub id: String,
    pub position: Vec2,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapTerrainFeature {
    pub id: String,
    pub bounds: Rect,
    pub kind: TerrainKind,
}

impl FieldConfig {
    /// Shared edges belong to the rectangle starting there. The outer field edge is inclusive.
    pub fn territory_contains(&self, territory: Rect, point: Vec2) -> bool {
        let right = territory.x + territory.width;
        let bottom = territory.y + territory.height;
        point.x >= territory.x
            && point.y >= territory.y
            && (point.x < right || (right == self.width && point.x == right))
            && (point.y < bottom || (bottom == self.height && point.y == bottom))
    }

    pub fn contains_disk(&self, point: Vec2, radius: f64) -> bool {
        let x = f64::from(point.x);
        let y = f64::from(point.y);
        x - radius >= 0.0
            && y - radius >= 0.0
            && x + radius <= f64::from(self.width)
            && y + radius <= f64::from(self.height)
    }

    pub fn bounds(&self) -> Rect {
        Rect {
            x: 0.0,
            y: 0.0,
            width: self.width,
            height: self.height,
        }
    }
}

impl MapDefinition {
    pub fn home_area(&self) -> Rect {
        match self.symmetry_axis {
            SymmetryAxis::Vertical => Rect {
                x: 0.0,
                y: 0.0,
                width: self.field.width / 2.0,
                height: self.field.height,
            },
            SymmetryAxis::Horizontal => Rect {
                x: 0.0,
                y: 0.0,
                width: self.field.width,
                height: self.field.height / 2.0,
            },
        }
    }

    pub fn reflect_point(&self, point: Vec2) -> Vec2 {
        match self.symmetry_axis {
            SymmetryAxis::Vertical => Vec2 {
                x: self.field.width - point.x,
                y: point.y,
            },
            SymmetryAxis::Horizontal => Vec2 {
                x: point.x,
                y: self.field.height - point.y,
            },
        }
    }

    pub fn reflect_rect(&self, rect: Rect) -> Rect {
        match self.symmetry_axis {
            SymmetryAxis::Vertical => Rect {
                x: self.field.width - rect.x - rect.width,
                ..rect
            },
            SymmetryAxis::Horizontal => Rect {
                y: self.field.height - rect.y - rect.height,
                ..rect
            },
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerType {
    #[default]
    External,
    Cpu,
}

impl ControllerType {
    pub fn is_external(&self) -> bool {
        *self == Self::External
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[serde(from = "SavedTeamConfig")]
pub struct TeamConfig {
    #[serde(default, skip_serializing_if = "ControllerType::is_external")]
    pub controller_type: ControllerType,
    pub id: TeamId,
    pub name: String,
    pub color: String,
    pub territory: Rect,
    pub jail: Rect,
    pub flags: Vec<FlagConfig>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SavedTeamConfig {
    #[serde(default, skip_serializing_if = "ControllerType::is_external")]
    controller_type: ControllerType,
    id: TeamId,
    name: String,
    color: String,
    territory: Rect,
    jail: Rect,
    flags: Vec<FlagConfig>,
    #[serde(default, rename = "spawns")]
    _spawns: serde::de::IgnoredAny,
}

impl From<SavedTeamConfig> for TeamConfig {
    fn from(saved: SavedTeamConfig) -> Self {
        Self {
            controller_type: saved.controller_type,
            id: saved.id,
            name: saved.name,
            color: saved.color,
            territory: saved.territory,
            jail: saved.jail,
            flags: saved.flags,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlagConfig {
    pub id: FlagId,
    pub position: Vec2,
    pub defender_exclusion_radius: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitArchetype {
    pub id: String,
    pub count: u16,
    pub radius: f32,
    pub top_speed: f32,
    pub forward_acceleration: f32,
    pub rearward_acceleration: f32,
    pub lateral_acceleration: f32,
    pub angular_acceleration: f32,
    pub flag_speed_multiplier: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PracticeUnitStats {
    pub radius: f32,
    pub top_speed: f32,
    pub forward_acceleration: f32,
    pub rearward_acceleration: f32,
    pub lateral_acceleration: f32,
    pub angular_acceleration: f32,
    pub flag_speed_multiplier: f32,
}

impl Default for PracticeUnitStats {
    fn default() -> Self {
        Self {
            radius: 1.2,
            top_speed: 12.0,
            forward_acceleration: 24.0,
            rearward_acceleration: 16.0,
            lateral_acceleration: 14.0,
            angular_acceleration: 8.0,
            flag_speed_multiplier: 0.75,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerrainPatch {
    pub id: TerrainId,
    pub bounds: Rect,
    pub kind: TerrainKind,
    #[serde(default)]
    pub priority: i16,
    #[serde(default)]
    pub effect: Option<TerrainEffect>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerrainKind {
    Wall,
    Grass,
    Ice,
    Lava,
    Water,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerrainEffect {
    pub acceleration_multiplier: f32,
    pub max_speed_multiplier: f32,
    pub linear_damping: f32,
    #[serde(default)]
    pub hazard: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ValidationError {
    pub path: String,
    pub message: String,
}

fn deserialize_wire_integer<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<u64, D::Error> {
    let value = u64::deserialize(deserializer)?;
    if value > MAX_WIRE_INTEGER {
        return Err(serde::de::Error::custom(
            "integer exceeds the protocol-v2 safe maximum",
        ));
    }
    Ok(value)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchPhase {
    Lobby,
    Running,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionRole {
    Host,
    Spectator,
    Controller,
    Practice,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Envelope<T> {
    pub protocol_version: u16,
    #[serde(deserialize_with = "deserialize_wire_integer")]
    pub sequence: u64,
    #[serde(deserialize_with = "deserialize_wire_integer")]
    pub tick: u64,
    #[serde(flatten)]
    pub message: T,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum ClientMessage {
    Join(JoinPayload),
    ConfigureMatch(ConfigureMatchPayload),
    ConfigureTeam(ConfigureTeamPayload),
    SetTeamReady(SetTeamReadyPayload),
    StartMatch(EmptyPayload),
    PauseMatch(EmptyPayload),
    ResumeMatch(EmptyPayload),
    ResetMatch(EmptyPayload),
    ResetPractice(ResetPracticePayload),
    UnitInputs(UnitInputsPayload),
    RequestKeyframe(EmptyPayload),
    Ping(PingPayload),
}

pub type ClientEnvelope = Envelope<ClientMessage>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum ServerMessage {
    Welcome(WelcomePayload),
    MatchConfig(MatchConfig),
    StateSnapshot(StateSnapshot),
    GameEvent(GameEvent),
    ScoreBreak(ScoreBreakPayload),
    Ack(AckPayload),
    Error(ErrorPayload),
    Pong(PongPayload),
}

pub type ServerEnvelope = Envelope<ServerMessage>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmptyPayload {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JoinPayload {
    pub role: SessionRole,
    #[serde(default)]
    pub team_id: Option<TeamId>,
    #[serde(default)]
    pub client_name: Option<String>,
    #[serde(default)]
    pub credential: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigureMatchPayload {
    pub config: MatchConfig,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigureTeamPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<UnitSetup>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamSetup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<UnitSetup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitSetup {
    pub unit_id: UnitId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_position: Option<Vec2>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamReadyPayload {
    pub ready: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResetPracticePayload {
    pub stats: PracticeUnitStats,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitInputsPayload {
    pub inputs: Vec<UnitInput>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitInput {
    pub unit_id: UnitId,
    pub forward: f32,
    pub lateral: f32,
    pub turn: f32,
}

impl UnitInput {
    pub fn is_valid(&self) -> bool {
        [&self.forward, &self.lateral, &self.turn]
            .into_iter()
            .all(|value| value.is_finite() && (-1.0..=1.0).contains(value))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PingPayload {
    pub nonce: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WelcomePayload {
    pub connection_id: String,
    pub role: SessionRole,
    pub team_id: Option<TeamId>,
    pub phase: MatchPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tournament: Option<TournamentFixtureLink>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TournamentFixtureLink {
    pub title: String,
    pub bracket_path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateSnapshot {
    pub phase: MatchPhase,
    pub scores: Vec<TeamScore>,
    pub teams: Vec<TeamState>,
    pub units: Vec<UnitState>,
    pub flags: Vec<FlagState>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScoreBreakPayload {
    // A present null clears the countdown. The field itself is required in v2.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub countdown: Option<ScoreCountdown>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScoreCountdown {
    pub team_ids: Vec<TeamId>,
    pub seconds_remaining: u8,
    pub resets_field: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamScore {
    pub team_id: TeamId,
    pub score: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamState {
    pub team_id: TeamId,
    pub controller_connected: bool,
    pub controller_connection_id: Option<String>,
    pub last_processed_sequence: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitState {
    pub id: UnitId,
    pub team_id: TeamId,
    pub archetype_id: String,
    pub position: Vec2,
    pub velocity: Vec2,
    pub rotation: f32,
    pub angular_velocity: f32,
    pub jailed: bool,
    #[serde(default)]
    pub jail_locked: bool,
    pub carrying_flag_id: Option<FlagId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlagState {
    pub id: FlagId,
    pub team_id: TeamId,
    pub position: Vec2,
    pub carrier_unit_id: Option<UnitId>,
    pub at_base: bool,
    pub captured: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GameEvent {
    pub event_id: u64,
    pub kind: GameEventKind,
    pub team_id: Option<TeamId>,
    pub unit_id: Option<UnitId>,
    pub other_unit_id: Option<UnitId>,
    pub flag_id: Option<FlagId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Vec2>,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameEventKind {
    MatchStarted,
    MatchPaused,
    MatchResumed,
    MatchReset,
    ControllerConnected,
    ControllerDisconnected,
    ControllerTimedOut,
    Tagged,
    Jailbreak,
    FlagPickedUp,
    FlagDropped,
    FlagReturned,
    Scored,
    RoundReset,
    TerrainHazard,
    ArenaExpiring,
    ArenaEnded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AckPayload {
    pub acknowledged_sequence: u64,
    pub applied_tick: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub field_path: Option<String>,
    #[serde(default)]
    pub related_sequence: Option<u64>,
    pub recoverable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PongPayload {
    pub nonce: String,
}
