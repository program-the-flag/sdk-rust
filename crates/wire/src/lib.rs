//! Shared Program the Flag protocol-v2 types and wire helpers.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Protocol revision recorded in replay headers.
pub const PROTOCOL_VERSION: u16 = 2;
/// Simulation milliseconds before stale unit inputs become neutral.
pub const INPUT_GRACE_MILLIS: u64 = 250;
/// Default simulation steps per second.
pub const DEFAULT_TICK_RATE_HZ: u16 = 30;
/// Default state broadcasts per second.
pub const DEFAULT_UPDATE_RATE_HZ: u16 = 20;
/// Default per-controller input batch limit per second.
pub const DEFAULT_MAX_INPUT_RATE_HZ: u16 = 30;
/// Default seconds a tagged unit must wait before it can be freed.
pub const DEFAULT_JAIL_LOCK_SECONDS: u16 = 5;
/// Active seconds a jail stays unavailable after a successful rescue.
pub const DEFAULT_JAILBREAK_COOLDOWN_SECONDS: u16 = 15;
/// Fraction of top speed a flag carrier keeps by default.
pub const DEFAULT_FLAG_SPEED_MULTIPLIER: f32 = 0.99;
/// Highest configurable input batch limit per controller per second.
pub const MAX_CONFIGURED_INPUT_RATE_HZ: u16 = 60;
/// Minimum configurable simulation or broadcast rate in hertz.
pub const MIN_RATE_HZ: u16 = 10;
/// Maximum simulation steps per second.
pub const MAX_TICK_RATE_HZ: u16 = 60;
/// Maximum state broadcasts per second.
pub const MAX_UPDATE_RATE_HZ: u16 = 20;
/// Maximum number of teams in a match configuration.
pub const MAX_TEAMS: usize = 8;
/// Per-team roster limit for a standard account.
pub const STANDARD_MAX_UNITS_PER_TEAM: u32 = 20;
/// Largest hosted roster per team.
pub const MAX_UNITS_PER_TEAM: u32 = 100;
/// Largest total roster across all teams in a hosted match.
pub const MAX_TOTAL_UNITS: usize = 200;
/// Maximum per team in a browser-hosted Local Practice custom match.
pub const LOCAL_MAX_UNITS_PER_TEAM: u32 = 200;
/// Maximum across all teams in a browser-hosted Local Practice custom match.
pub const LOCAL_MAX_TOTAL_UNITS: usize = 400;
/// Maximum number of flag bases per team.
pub const MAX_FLAGS_PER_TEAM: u16 = 4;
/// Longest whole-minute regulation that leaves room for overtime in a hosted arena.
pub const MAX_REGULATION_MINUTES: u16 = 118;
/// Maximum number of configured terrain patches.
pub const MAX_TERRAIN_PATCHES: usize = 128;
/// Maximum UTF-8 length in bytes of a protocol identifier.
pub const MAX_IDENTIFIER_BYTES: usize = 64;
/// Largest integer that remains exact on JavaScript protocol clients.
pub const MAX_WIRE_INTEGER: u64 = 9_007_199_254_740_991;
/// Maximum width or height of an authored [`MapDefinition`], in world units.
/// A manually configured match field can be up to 10,000 units on each axis.
pub const MAX_FIELD_DIMENSION: f32 = 9_000.0;

const fn default_max_input_rate_hz() -> u16 {
    DEFAULT_MAX_INPUT_RATE_HZ
}

const fn default_jailbreak_cooldown_seconds() -> u16 {
    DEFAULT_JAILBREAK_COOLDOWN_SECONDS
}

const fn default_jail_lock_seconds() -> u16 {
    DEFAULT_JAIL_LOCK_SECONDS
}

/// Stable team identifier used in configuration and snapshots.
pub type TeamId = String;
/// Unit identifier as supplied by the roster and snapshots.
pub type UnitId = String;
/// Identifier of a flag in configuration and game state.
pub type FlagId = String;
/// Identifier of a configured terrain patch.
pub type TerrainId = String;

/// Compose the roster unit identifier from a team ID, archetype ID and ordinal.
pub fn unit_id(team_id: &str, archetype_id: &str, ordinal: u16) -> UnitId {
    format!("{team_id}-{archetype_id}-{ordinal}")
}

/// Two-dimensional world coordinate or vector. The origin is at the top left of the field.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Vec2 {
    /// Horizontal world coordinate or vector component, increasing to the right.
    pub x: f32,
    /// Vertical world coordinate or vector component, increasing downwards.
    pub y: f32,
}

impl Vec2 {
    /// Vector whose horizontal and vertical components are both zero.
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    /// True when both vector components are finite numbers.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// Axis-aligned rectangle in field units with origin at its upper-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rect {
    /// Horizontal world coordinate or vector component, increasing to the right.
    pub x: f32,
    /// Vertical world coordinate or vector component, increasing downwards.
    pub y: f32,
    /// Horizontal extent in field units.
    pub width: f32,
    /// Vertical extent in field units.
    pub height: f32,
}

impl Rect {
    /// Return the midpoint of the rectangle in world coordinates.
    pub fn center(self) -> Vec2 {
        Vec2 {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }

    /// Test whether the point is inside or on any edge of this rectangle.
    pub fn contains(self, point: Vec2) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x <= self.x + self.width
            && point.y <= self.y + self.height
    }

    /// Squared distance in field units from the point to the nearest part of the rectangle. Returns
    /// zero inside.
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

    /// Test for positive-area intersection. Rectangles that only touch at an edge do not overlap.
    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.width
            && self.x + self.width > other.x
            && self.y < other.y + other.height
            && self.y + self.height > other.y
    }
}

/// Authoritative simulation settings. Fetch match defaults for a complete base configuration
/// before hosting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchConfig {
    /// Seed used for deterministic match simulation.
    pub seed: u64,
    /// Simulation steps per second.
    pub tick_rate_hz: u16,
    /// Target state broadcasts per second.
    pub update_rate_hz: u16,
    /// Maximum input batches per second per controller, across all its units.
    #[serde(default = "default_max_input_rate_hz")]
    pub max_input_rate_hz: u16,
    /// Seconds of active play after a tag or hazard before a prisoner can move or be rescued.
    #[serde(default = "default_jail_lock_seconds")]
    pub jail_lock_seconds: u16,
    /// Active seconds before another rescue. Free units still inside at expiry are jailed.
    #[serde(default = "default_jailbreak_cooldown_seconds")]
    pub jailbreak_cooldown_seconds: u16,
    /// Playable rectangular field dimensions in world units.
    pub field: FieldConfig,
    /// Number of flags defended by each team.
    pub flags_per_team: u16,
    /// Teams participating in this match or fixture.
    pub teams: Vec<TeamConfig>,
    /// Unit archetypes and counts shared by every team.
    pub roster: Vec<UnitArchetype>,
    /// Terrain patches with geometry and surface properties.
    #[serde(default)]
    pub terrain: Vec<TerrainPatch>,
    /// Optional map definition describing the home side and its axis of symmetry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<MapDefinition>,
    /// Lobby names, spawn overrides and readiness keyed by team ID.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub team_setup: BTreeMap<TeamId, TeamSetup>,
}

/// Width and height of the rectangular playing field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FieldConfig {
    /// Horizontal extent in field units.
    pub width: f32,
    /// Vertical extent in field units.
    pub height: f32,
}

/// Versioned field layout used to construct both teams' territories.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapDefinition {
    /// Map data format version.
    pub version: u16,
    /// Playable rectangular field dimensions in world units.
    pub field: FieldConfig,
    /// Axis across which the home bases and mirrored terrain are reflected.
    pub symmetry_axis: SymmetryAxis,
    /// Mirror terrain from the home half. When false, terrain uses whole-field coordinates.
    #[serde(default = "default_mirror_terrain", skip_serializing_if = "is_true")]
    pub mirror_terrain: bool,
    /// Rotate the opposing jail about the field center independently of the rest of the layout.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub diagonal_jails: bool,
    /// Rotate opposing flags 180 degrees instead of reflecting them across the symmetry axis.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rotate_flags: bool,
    /// Defender exclusion radius around each flag, in field units.
    pub flag_zone_radius: f32,
    /// Jail and flag layout on the authored half of the map.
    pub home: MapHome,
    /// Authored terrain features used to build this map.
    pub terrain: Vec<MapTerrainFeature>,
}

const fn default_mirror_terrain() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

/// Mirror axis used to reflect the authored home layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SymmetryAxis {
    /// Mirror left to right across the vertical center line.
    Vertical,
    /// Mirror top to bottom across the horizontal center line.
    Horizontal,
}

/// Jail and flag bases on the authored half of the field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[serde(from = "SavedMapHome")]
pub struct MapHome {
    /// Rectangle holding opponents jailed by tags or hazards.
    pub jail: Rect,
    /// Flags and their positions on the field.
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

/// Named flag base in a map definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapFlag {
    /// Identifier of this entry, used in references to it.
    pub id: String,
    /// World-space center in field units.
    pub position: Vec2,
}

/// Surface and geometry of one authored terrain feature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapTerrainFeature {
    /// Identifier of this entry, used in references to it.
    pub id: String,
    /// Axis-aligned rectangle occupied by the feature, in field units.
    pub bounds: Rect,
    /// Surface category determining default movement or collision behavior.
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

    /// Test whether the entire disk centered at the given point lies within the field.
    pub fn contains_disk(&self, point: Vec2, radius: f64) -> bool {
        let x = f64::from(point.x);
        let y = f64::from(point.y);
        x - radius >= 0.0
            && y - radius >= 0.0
            && x + radius <= f64::from(self.width)
            && y + radius <= f64::from(self.height)
    }

    /// Return the rectangle spanning the entire field from the world origin.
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
    /// Return the authored half of the field before reflection.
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

    /// Mirror a point across the map's symmetry axis into the opposite half.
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

    /// Mirror a rectangle across the map's symmetry axis, preserving its dimensions.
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

    /// Map a home flag to its opposing position.
    pub fn away_flag(&self, point: Vec2) -> Vec2 {
        if self.rotate_flags {
            Vec2 {
                x: self.field.width - point.x,
                y: self.field.height - point.y,
            }
        } else {
            self.reflect_point(point)
        }
    }

    /// Return the opposing team's jail.
    pub fn away_jail(&self) -> Rect {
        let jail = self.home.jail;
        if self.diagonal_jails {
            Rect {
                x: self.field.width - (jail.x + jail.width),
                y: self.field.height - (jail.y + jail.height),
                ..jail
            }
        } else {
            self.reflect_rect(jail)
        }
    }
}

/// Source of commands for a team's units.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControllerType {
    /// A client program supplies movement commands for this team.
    #[default]
    External,
    /// The server runs this team's built-in controller.
    Cpu,
    /// Coordinated, predictive opponent running on the same simulation.
    CpuAdvanced,
    /// Perimeter defense, coordinated interceptions and pressure-aware attacks.
    CpuXtreme,
}

impl ControllerType {
    /// Built-in controllers reserve the slot and provide their own inputs.
    pub fn is_cpu(&self) -> bool {
        matches!(self, Self::Cpu | Self::CpuAdvanced | Self::CpuXtreme)
    }

    /// True for a team waiting for an external program to control it.
    pub fn is_external(&self) -> bool {
        *self == Self::External
    }
}

/// One team's controller, home territory, jail and flag bases.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[serde(from = "SavedTeamConfig")]
pub struct TeamConfig {
    /// Selects an external bot or the server CPU. The default is external.
    #[serde(default, skip_serializing_if = "ControllerType::is_external")]
    pub controller_type: ControllerType,
    /// Identifier of this entry, used in references to it.
    pub id: TeamId,
    /// Display name shown to players.
    pub name: String,
    /// Team color used for rendering.
    pub color: String,
    /// Team's home rectangle, where its free units can tag opponents and return flags.
    pub territory: Rect,
    /// Rectangle holding opponents jailed by tags or hazards.
    pub jail: Rect,
    /// Flags and their positions on the field.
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

/// Flag base and the surrounding defender exclusion zone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlagConfig {
    /// Identifier of this entry, used in references to it.
    pub id: FlagId,
    /// World-space center in field units.
    pub position: Vec2,
    /// Radius of the area around the flag that its defenders cannot enter, in field units.
    pub defender_exclusion_radius: f32,
}

/// Physical properties and per-team count of one roster class.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitArchetype {
    /// Identifier of this entry, used in references to it.
    pub id: String,
    /// Number of units of this archetype on each team.
    pub count: u16,
    /// Collision radius in field units.
    pub radius: f32,
    /// Maximum movement speed in field units per second before terrain and carrying modifiers.
    pub top_speed: f32,
    /// Forward acceleration along the unit's facing, in field units per second squared.
    pub forward_acceleration: f32,
    /// Reverse acceleration in field units per second squared.
    pub rearward_acceleration: f32,
    /// Sideways acceleration in field units per second squared.
    pub lateral_acceleration: f32,
    /// Turning acceleration in radians per second squared.
    pub angular_acceleration: f32,
    /// Factor applied to top speed while carrying a flag.
    pub flag_speed_multiplier: f32,
}

/// Physical properties applied when a practice host resets a configurable arena.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PracticeUnitStats {
    /// Collision radius in field units.
    pub radius: f32,
    /// Maximum movement speed in field units per second before terrain and carrying modifiers.
    pub top_speed: f32,
    /// Forward acceleration along the unit's facing, in field units per second squared.
    pub forward_acceleration: f32,
    /// Reverse acceleration in field units per second squared.
    pub rearward_acceleration: f32,
    /// Sideways acceleration in field units per second squared.
    pub lateral_acceleration: f32,
    /// Turning acceleration in radians per second squared.
    pub angular_acceleration: f32,
    /// Factor applied to top speed while carrying a flag.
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
            flag_speed_multiplier: DEFAULT_FLAG_SPEED_MULTIPLIER,
        }
    }
}

/// Configured terrain rectangle with precedence and optional movement effects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerrainPatch {
    /// Identifier of this entry, used in references to it.
    pub id: TerrainId,
    /// Axis-aligned rectangle occupied by the feature, in field units.
    pub bounds: Rect,
    /// Surface category determining default movement or collision behavior.
    pub kind: TerrainKind,
    /// Higher values take precedence among overlapping terrain effects.
    #[serde(default)]
    pub priority: i16,
    /// Required for every non-wall patch in a resolved match configuration. Omit for walls.
    /// When expanding an authored map, the server fills in the effect from the surface kind.
    #[serde(default)]
    pub effect: Option<TerrainEffect>,
}

/// Surface category used to derive movement, collision and hazard rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerrainKind {
    /// Impassable terrain blocking units.
    Wall,
    /// Standard movement surface.
    Grass,
    /// Slippery surface with reduced acceleration and damping by default.
    Ice,
    /// Hazardous terrain by default.
    Lava,
    /// Surface that reduces speed and acceleration by default.
    Water,
}

/// Movement modifiers applied to units on a terrain patch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerrainEffect {
    /// Factor applied to the unit's acceleration on this surface.
    pub acceleration_multiplier: f32,
    /// Factor applied to the unit's top speed on this surface.
    pub max_speed_multiplier: f32,
    /// Velocity damping coefficient on this surface, per second.
    pub linear_damping: f32,
    /// Whether this surface returns carried flags and sends units to an opposing jail, chosen uniformly when there are multiple opponents.
    #[serde(default)]
    pub hazard: bool,
}

/// Location and explanation of an invalid configuration value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ValidationError {
    /// Path of the invalid configuration field.
    pub path: String,
    /// Human-readable description for display or diagnostics.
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

/// Simulation lifecycle controlling when setup, movement and host commands are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchPhase {
    /// Team setup and host configuration are available before play.
    Lobby,
    /// The simulation is active and accepts movement inputs.
    Running,
    /// The host has paused a running match.
    Paused,
}

/// Requested permissions for a protocol connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionRole {
    /// Arena owner connection for match lifecycle commands.
    Host,
    /// Read-only connection for watching play.
    Spectator,
    /// Controls the external units belonging to one team.
    Controller,
    /// Controls the player side of a private practice arena.
    Practice,
}

/// Message wrapper carrying a sequence, tick and type-specific body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Envelope<T> {
    /// Sender's per-connection sequence number.
    #[serde(deserialize_with = "deserialize_wire_integer")]
    pub sequence: u64,
    /// Authoritative simulation tick on server messages or latest observed tick on client commands.
    #[serde(deserialize_with = "deserialize_wire_integer")]
    pub tick: u64,
    /// Typed protocol message containing the discriminator and payload.
    #[serde(flatten)]
    pub message: T,
}

/// Command sent from one connection to the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum ClientMessage {
    /// Request admission to a socket with role-specific credentials.
    Join(JoinPayload),
    /// Host applies the full lobby configuration.
    ConfigureMatch(ConfigureMatchPayload),
    /// Controller updates team or unit setup.
    ConfigureTeam(ConfigureTeamPayload),
    /// Controller signals or withdraws lobby readiness.
    SetTeamReady(SetTeamReadyPayload),
    /// Host starts a standard match.
    StartMatch(EmptyPayload),
    /// Host pauses a running standard match.
    PauseMatch(EmptyPayload),
    /// Host resumes a paused standard match.
    ResumeMatch(EmptyPayload),
    /// Host returns the match to its starting lobby state.
    ResetMatch(EmptyPayload),
    /// Host restarts practice using the supplied unit stats.
    ResetPractice(ResetPracticePayload),
    /// Browser-managed practice host reports whether its tab is visible.
    PracticeVisibility(PracticeVisibilityPayload),
    /// Movement requests for this controller's units.
    UnitInputs(UnitInputsPayload),
    /// Request a full state baseline after a missing delta.
    RequestKeyframe(EmptyPayload),
    /// Submit controller latency and state-gap samples if negotiated.
    ConnectionSamples(ConnectionSamples),
    /// Request a pong with the supplied nonce.
    Ping(PingPayload),
}

/// Largest allowed number of samples in a connection metrics series.
pub const MAX_CONNECTION_SAMPLES: usize = 160;

/// Bounded latency and state timing samples collected by a controller.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionSamples {
    /// Input acknowledgment round-trip times in milliseconds.
    pub ack_ms: Vec<u16>,
    /// Intervals between successive game state updates in milliseconds.
    pub state_gap_ms: Vec<u16>,
}

/// Outgoing envelope carrying a client command.
pub type ClientEnvelope = Envelope<ClientMessage>;

/// Server reply or notification delivered to a connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum ServerMessage {
    /// Confirms admission and the role granted by the server.
    Welcome(WelcomePayload),
    /// Current authoritative match configuration.
    MatchConfig(MatchConfig),
    /// Complete unit, flag and team state at the event tick.
    StateSnapshot(StateSnapshot),
    /// A discrete gameplay or arena lifecycle occurrence.
    GameEvent(GameEvent),
    /// An optional score countdown begins, changes or clears.
    ScoreBreak(ScoreBreakPayload),
    /// Terminal result for a spectator, host or controller that negotiated matchResult=1.
    MatchResult(MatchResultPayload),
    /// Identifies the accepted command and, for inputs, the earliest eligible simulation tick.
    Ack(AckPayload),
    /// Server rejection including a machine-readable reason.
    Error(ErrorPayload),
    /// Echo of a previously sent ping nonce.
    Pong(PongPayload),
}

/// How a match was decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchDecision {
    /// A single team led when regulation or manual play ended.
    Score,
    /// The first clear lead in overtime.
    SuddenDeath,
    /// The score leaders were separated by successful flag pickups.
    Pickups,
    /// A tournament winner was drawn uniformly from the remaining tied teams.
    Random,
    /// Multiple teams shared the lead after all applicable tiebreakers.
    Draw,
}

/// Final outcome of a completed match, including bracket tiebreak decisions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchResultPayload {
    /// Absent on archived results from before overtime decisions were recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<MatchDecision>,
    /// Winning team ID, or null for a draw.
    pub winner: Option<TeamId>,
    /// Final team identities and scores in field order.
    pub teams: Vec<FinalTeamScore>,
    /// Return destination for a tournament fixture.
    pub tournament: Option<TournamentFixtureLink>,
}

/// Display identity and final points for one participating team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinalTeamScore {
    /// Successful steals across the entire match, including returned flags.
    #[serde(default)]
    pub flag_pickups: u32,
    /// Team identifier from the match configuration.
    pub id: TeamId,
    /// Display name at the end of the match.
    pub name: String,
    /// Configured team color.
    pub color: String,
    /// Points recorded when the match finished.
    pub score: u32,
}

/// Incoming envelope carrying a server message.
pub type ServerEnvelope = Envelope<ServerMessage>;

/// Empty JSON object for commands without arguments.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmptyPayload {}

/// Role, identity and credential sent to join a socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct JoinPayload {
    /// Socket role selecting host, team controller or practice player permissions.
    pub role: SessionRole,
    /// Requested team for a controller join. Other roles can omit it.
    #[serde(default)]
    pub team_id: Option<TeamId>,
    /// Optional diagnostic name sent with the join message.
    #[serde(default)]
    pub client_name: Option<String>,
    /// Secret key authorizing control of this team or practice arena.
    #[serde(default)]
    pub credential: Option<String>,
}

/// Complete replacement configuration sent by the host in the lobby.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigureMatchPayload {
    /// Complete replacement match configuration.
    pub config: MatchConfig,
}

/// Partial setup for the connected team. Omitted properties keep their current values.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigureTeamPayload {
    /// Display name shown to players.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional unit overrides keyed by actual roster unit IDs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<UnitSetup>,
}

/// Current team setup and lobby readiness reported by the server.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamSetup {
    /// Display name shown to players.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Unit entries indexed by their IDs when selecting a unit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub units: Vec<UnitSetup>,
    /// Whether this team has signaled lobby readiness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<bool>,
}

/// Optional name, starting position and heading overrides for one unit in the actual roster.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitSetup {
    /// Identifier of the unit in the current roster.
    pub unit_id: UnitId,
    /// Display name shown to players.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional world-space spawn center inside the team's territory. Omit to retain the current
    /// placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_position: Option<Vec2>,
    /// Optional spawn heading in radians, clockwise from the positive X axis.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starting_rotation: Option<f32>,
}

/// Controller request to set its lobby ready flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetTeamReadyPayload {
    /// Whether this team has signaled lobby readiness.
    pub ready: bool,
}

/// Host command to restart practice with replacement unit stats.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResetPracticePayload {
    /// Replacement physical properties for the practice roster.
    pub stats: PracticeUnitStats,
}

/// Page visibility reported by the host of a browser-managed practice arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PracticeVisibilityPayload {
    /// True while the practice tab is visible. A continuously hidden tab expires after five minutes.
    pub visible: bool,
}

/// One controller's batch of commands for distinct units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitInputsPayload {
    /// One movement request per distinct controlled unit ID.
    pub inputs: Vec<UnitInput>,
}

/// Movement request for one unit during running play. Zero releases an axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitInput {
    /// Identifier of the unit in the current roster.
    pub unit_id: UnitId,
    /// Longitudinal thrust in [-1, 1]. Positive accelerates along the facing direction and negative
    /// reverses.
    pub forward: f32,
    /// Sideways thrust in [-1, 1]. Positive accelerates toward the unit's local right.
    pub lateral: f32,
    /// Turning input in [-1, 1]. Positive rotates clockwise on screen.
    pub turn: f32,
}

impl UnitInput {
    /// True if all three movement axes are finite and inside [-1, 1].
    pub fn is_valid(&self) -> bool {
        [&self.forward, &self.lateral, &self.turn]
            .into_iter()
            .all(|value| value.is_finite() && (-1.0..=1.0).contains(value))
    }
}

/// Client-generated token used to identify the matching pong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PingPayload {
    /// Correlation value sent by ping and echoed unchanged by pong.
    pub nonce: String,
}

/// Server acknowledgment of a successful join and the granted role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WelcomePayload {
    /// Identifier assigned to the accepted WebSocket connection.
    pub connection_id: String,
    /// Socket role selecting host, team controller or practice player permissions.
    pub role: SessionRole,
    /// Team identifier used in the arena or tournament.
    pub team_id: Option<TeamId>,
    /// Current simulation phase (lobby, running or paused).
    pub phase: MatchPhase,
    /// Tournament bracket information, when this arena belongs to a fixture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tournament: Option<TournamentFixtureLink>,
    /// Whether the server negotiated controller metric samples.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_metrics: Option<bool>,
}

/// Tournament title and bracket link associated with the assigned match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TournamentFixtureLink {
    /// Display title of the tournament.
    pub title: String,
    /// Name of the stage in the tournament bracket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_name: Option<String>,
    /// Browser path to this fixture's tournament bracket.
    pub bracket_path: String,
}

/// Authoritative time left in the current period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MatchClock {
    /// True during sudden death.
    pub overtime: bool,
    /// Whole seconds remaining, rounded up.
    pub seconds_remaining: u32,
}

/// Complete decoded game state at one server tick. Use team IDs to select your own units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StateSnapshot {
    /// Current simulation phase (lobby, running or paused).
    pub phase: MatchPhase,
    /// Current period and countdown. Absent for practice and untimed play.
    #[serde(default)]
    pub clock: Option<MatchClock>,
    /// Remaining active ticks per cooling jail, keyed by its owning team ID.
    #[serde(default)]
    pub jailbreak_cooldown_ticks: BTreeMap<TeamId, u32>,
    /// Cumulative points and flag pickups by team.
    pub scores: Vec<TeamScore>,
    /// Teams participating in this match or fixture.
    pub teams: Vec<TeamState>,
    /// Current state of every unit on the field, including jailed units.
    pub units: Vec<UnitState>,
    /// Current flag positions, carriers and capture status.
    pub flags: Vec<FlagState>,
}

/// Start, update or end of a score countdown. Request score breaks at connection time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScoreBreakPayload {
    // A present null clears the countdown. The field itself is required in v2.
    /// Current score break, or null when play can resume.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub countdown: Option<ScoreCountdown>,
}

/// Scoring teams and countdown before play resumes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScoreCountdown {
    /// IDs of the teams credited in this score countdown.
    pub team_ids: Vec<TeamId>,
    /// Whole seconds remaining in the score break.
    pub seconds_remaining: u8,
    /// Whether the break ends with units and flags reset for a new round.
    pub resets_field: bool,
}

/// Points scored by one team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamScore {
    /// All successful pickups in regulation and overtime, including repeat steals.
    #[serde(default)]
    pub flag_pickups: u32,
    /// Team identifier used in the arena or tournament.
    pub team_id: TeamId,
    /// Number of points scored by the team.
    pub score: u32,
}

/// Connection and command-processing status for a team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamState {
    /// Team identifier used in the arena or tournament.
    pub team_id: TeamId,
    /// Whether a controller is connected to this team.
    pub controller_connected: bool,
    /// Active connection's ID, or null when disconnected.
    pub controller_connection_id: Option<String>,
    /// Latest processed controller sequence, or null before one is available.
    pub last_processed_sequence: Option<u64>,
}

/// Position, movement and game status of a single unit at the snapshot tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnitState {
    /// Identifier of this entry, used in references to it.
    pub id: UnitId,
    /// Team identifier used in the arena or tournament.
    pub team_id: TeamId,
    /// Identifier of the matching entry in the configured roster.
    pub archetype_id: String,
    /// World-space center in field units.
    pub position: Vec2,
    /// World-space velocity in field units per second.
    pub velocity: Vec2,
    /// Heading in radians. Zero faces right and positive angles turn clockwise on screen.
    pub rotation: f32,
    /// Rotation rate in radians per second, positive clockwise on screen.
    pub angular_velocity: f32,
    /// Whether the unit is currently imprisoned.
    pub jailed: bool,
    /// Whether the jail lock still prevents movement and rescue after a tag or hazard.
    #[serde(default)]
    pub jail_locked: bool,
    /// Carried flag's ID, or null when the unit carries none.
    pub carrying_flag_id: Option<FlagId>,
}

/// Current location, carrier and scoring state of one team's flag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FlagState {
    /// Identifier of this entry, used in references to it.
    pub id: FlagId,
    /// Team identifier used in the arena or tournament.
    pub team_id: TeamId,
    /// World-space center in field units.
    pub position: Vec2,
    /// ID of the unit holding this flag, or null if it has no carrier.
    pub carrier_unit_id: Option<UnitId>,
    /// Whether the flag is at its configured starting position.
    pub at_base: bool,
    /// Whether the flag has been scored in the current round.
    pub captured: bool,
}

/// A discrete occurrence such as a tag, jailbreak or score. Participant fields depend on the
/// event kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GameEvent {
    /// Server-assigned identifier for this game event.
    pub event_id: u64,
    /// Event discriminator, such as tagged, jailbreak or scored.
    pub kind: GameEventKind,
    /// Team identifier used in the arena or tournament.
    pub team_id: Option<TeamId>,
    /// Identifier of the unit in the current roster.
    pub unit_id: Option<UnitId>,
    /// Other unit involved in the event, when applicable.
    pub other_unit_id: Option<UnitId>,
    /// Flag involved in the event, when applicable.
    pub flag_id: Option<FlagId>,
    /// Number of previously free units caught when a jailbreak cooldown ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejailed_count: Option<u16>,
    /// World-space event location when supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Vec2>,
    /// Human-readable description for display or diagnostics.
    pub message: String,
}

/// Category of gameplay or arena lifecycle notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameEventKind {
    /// Play started from the lobby.
    MatchStarted,
    /// The running match was paused.
    MatchPaused,
    /// Play continued after a pause.
    MatchResumed,
    /// The match returned to its initial state.
    MatchReset,
    /// A team controller joined.
    ControllerConnected,
    /// A team controller left.
    ControllerDisconnected,
    /// A controller's inputs became stale.
    ControllerTimedOut,
    /// A defending unit tagged an opponent in its territory.
    Tagged,
    /// A free teammate entered jail and released eligible units.
    Jailbreak,
    /// The jail owned by teamId has started its shared rescue cooldown.
    JailbreakCooldownStarted,
    /// The jail owned by teamId reopened after catching any free units inside.
    JailbreakCooldownEnded,
    /// A unit took an opposing flag.
    FlagPickedUp,
    /// A carrier lost its flag.
    FlagDropped,
    /// A flag returned to its base.
    FlagReturned,
    /// A team earned a point by bringing a flag home or jailing every opposing
    /// unit in a two-team game. A jail-only score has no flag ID.
    Scored,
    /// Units and flags reset for another round.
    RoundReset,
    /// A hazard sent a unit to an opposing jail. The event position is the impact point.
    TerrainHazard,
    /// The arena is approaching its expiry time.
    ArenaExpiring,
    /// The arena ended and play has stopped.
    ArenaEnded,
}

/// Server acceptance of a command, correlated with its connection-local sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AckPayload {
    /// Client command sequence accepted by the server.
    pub acknowledged_sequence: u64,
    /// Earliest simulation tick eligible to use the accepted inputs. A newer batch from the
    /// same team can supersede them before that tick. `None` for other commands.
    pub applied_tick: Option<u64>,
}

/// Structured command rejection indicating whether the session can continue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ErrorPayload {
    /// Machine-readable server error code.
    pub code: String,
    /// Human-readable rejection reason.
    pub message: String,
    /// Optional path to the invalid request field.
    #[serde(default)]
    pub field_path: Option<String>,
    /// Rejected command's sequence when the server can identify it.
    #[serde(default)]
    pub related_sequence: Option<u64>,
    /// Whether the connection can continue after this error.
    pub recoverable: bool,
}

/// Reply to a ping carrying the caller's nonce.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PongPayload {
    /// Correlation value sent by ping and echoed unchanged by pong.
    pub nonce: String,
}
