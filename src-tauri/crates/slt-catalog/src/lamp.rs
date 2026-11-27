//! The lamp index enumeration.
//!
//! BMW entries are transcribed from the `LAMPNRTEXTE` /
//! `TAB_AUSGANG_LEUCHTEN` table published by the BMW community. The same
//! numbering is shared across `FEM_20`, `BDC`, `BDC_G05` and `BDC_G11`. See
//! `docs/protocol-research.md` section 3.
//!
//! `ZN8_*` entries are a research placeholder set for Toyota GR86 / Subaru BRZ.
//! Their ids are local UI indices, not OEM output numbers.
//!
//! This is an index of *outputs*, not a set of commands: knowing that
//! `TMS_LEUCHTRING_L` is `0x30` says nothing about how to switch it on. That
//! part lives in the chassis catalog.

/// Where on the car a lamp sits, used to group the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LampGroup {
    Headlight,
    Indicator,
    Fog,
    Rear,
    Interior,
    Indicator2,
    /// FEM lamp functions: timed, and switched off by the module itself.
    Function,
}

impl LampGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Headlight => "Headlights",
            Self::Indicator => "Turn signals",
            Self::Fog => "Fog lights",
            Self::Rear => "Rear lights",
            Self::Interior => "Interior and accent",
            Self::Indicator2 => "Dashboard indicators",
            Self::Function => "Lamp functions (self-expiring)",
        }
    }
}

/// A single addressable lamp output.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Lamp {
    /// The `LAMPNR` value passed to lighting jobs.
    pub id: u8,
    /// BMW's code, for example `TMS_LEUCHTRING_L`.
    pub code: &'static str,
    /// Plain-English name shown in the UI.
    pub name: &'static str,
    pub group: LampGroup,
    /// Whether this output is a legally-required signalling device.
    ///
    /// Effects touching these are gated behind an extra confirmation, because
    /// misusing brake lights or indicators is both dangerous and illegal.
    pub safety_critical: bool,
    /// Whether to offer this lamp prominently. Decorative outputs make the best
    /// light show material and carry the least risk.
    pub featured: bool,
}

macro_rules! lamps {
    ($(($id:expr, $code:literal, $name:literal, $group:ident, $critical:literal, $featured:literal)),* $(,)?) => {
        pub const ALL: &[Lamp] = &[
            $(Lamp {
                id: $id,
                code: $code,
                name: $name,
                group: LampGroup::$group,
                safety_critical: $critical,
                featured: $featured,
            }),*
        ];
    };
}

lamps![
    (0x01, "AL_L", "Low beam, left", Headlight, false, true),
    (0x02, "AL_R", "Low beam, right", Headlight, false, true),
    (0x03, "TFL_L", "DRL, left", Headlight, false, true),
    (0x04, "TFL_R", "DRL, right", Headlight, false, true),
    (0x05, "SML_L", "Side marker, left", Headlight, false, true),
    (0x06, "SML_R", "Side marker, right", Headlight, false, true),
    (0x07, "FL_L", "High beam, left", Headlight, false, true),
    (0x08, "FL_R", "High beam, right", Headlight, false, true),
    (0x09, "POL_L", "Parking light, left", Headlight, false, true),
    (0x0A, "POL_R", "Parking light, right", Headlight, false, true),
    (0x0B, "NSW_L", "Front fog, left", Fog, false, true),
    (0x0C, "NSW_R", "Front fog, right", Fog, false, true),
    (0x0D, "FRA_V_L", "Front turn, left", Indicator, true, false),
    (0x0E, "FRA_V_R", "Front turn, right", Indicator, true, false),
    (0x10, "FRA_Z_L", "Side repeater, left", Indicator, true, false),
    (0x11, "FRA_Z_R", "Side repeater, right", Indicator, true, false),
    (0x12, "BIX_L", "Bi-xenon shutter, left", Headlight, false, true),
    (0x13, "BIX_R", "Bi-xenon shutter, right", Headlight, false, true),
    (0x14, "SL_L", "Outer taillight, left", Rear, false, true),
    (0x15, "SL_R", "Outer taillight, right", Rear, false, true),
    (0x16, "SL_2_L", "Inner taillight, left", Rear, false, true),
    (0x17, "SL_2_R", "Inner taillight, right", Rear, false, true),
    (0x18, "BL_L", "Brake light, left", Rear, true, false),
    (0x19, "BL_R", "Brake light, right", Rear, true, false),
    (0x1A, "BFD_L", "Brake force, left", Rear, true, false),
    (0x1B, "BFD_R", "Brake force, right", Rear, true, false),
    (0x1C, "NSL_L", "Rear fog, left", Rear, false, true),
    (0x1D, "NSL_R", "Rear fog, right", Rear, false, true),
    (0x1E, "RFS_L", "Reverse light, left", Rear, true, false),
    (0x1F, "RFS_R", "Reverse light, right", Rear, true, false),
    (0x20, "FRA_H_L", "Rear turn, left", Indicator, true, false),
    (0x21, "FRA_H_R", "Rear turn, right", Indicator, true, false),
    (0x22, "KZL", "License plate", Rear, false, true),
    (0x23, "BL_M", "Center brake light", Rear, true, false),
    (0x26, "WBL_LED", "Hazard indicator", Indicator2, true, false),
    (0x27, "LCI_0", "Ambient 0", Interior, false, true),
    (0x28, "LCI_1", "Ambient 1", Interior, false, true),
    (0x29, "LCI_2", "Ambient 2", Interior, false, true),
    (0x2A, "LCI_3", "Ambient 3", Interior, false, true),
    (0x2B, "LCI_4", "Ambient 4", Interior, false, true),
    (0x2C, "LCI_5", "Ambient 5", Interior, false, true),
    (0x2D, "LCI_6", "Ambient 6", Interior, false, true),
    (0x2E, "LCI_7", "Ambient 7", Interior, false, true),
    (0x2F, "LCI_8", "Ambient 8", Interior, false, true),
    (0x30, "TMS_LEUCHTRING_L", "Angel eye, left", Headlight, false, true),
    (0x31, "TMS_LEUCHTRING_R", "Angel eye, right", Headlight, false, true),
    (0x32, "TMS_SML_L", "Headlight marker, left", Headlight, false, true),
    (0x33, "TMS_SML_R", "Headlight marker, right", Headlight, false, true),
    (0x34, "TMS_DESIGN_L", "Headlight accent, left", Headlight, false, true),
    (0x35, "TMS_DESIGN_R", "Headlight accent, right", Headlight, false, true),
    (0x36, "LC_R0", "Rear carpet 0", Rear, false, true),
    (0x37, "LC_R1", "Rear carpet 1", Rear, false, true),
    (0x38, "LC_R2", "Rear carpet 2", Rear, false, true),
    (0x39, "LC_R3", "Rear carpet 3", Rear, false, true),
    (0x40, "PDC_LED", "PDC indicator", Indicator2, false, true),
    (0x41, "HDC_LED", "HDC indicator", Indicator2, false, true),
    (0x42, "SPECIAL_FUNCTION_1_LED", "Special function LED", Indicator2, false, true),
    (0x43, "MSA_LED", "Start/stop LED", Indicator2, false, true),
    (0x44, "SST_LED", "Sport mode LED", Indicator2, false, true),

    // ZN8 / ZC8 research lamps. IDs live above the BMW LAMPNR range so they
    // never collide. Local numbering for the UI only — not OEM output IDs.
    (0x80, "ZN8_DRL_L", "GR86/BRZ DRL, left", Headlight, false, true),
    (0x81, "ZN8_DRL_R", "GR86/BRZ DRL, right", Headlight, false, true),
    (0x82, "ZN8_LOW_L", "GR86/BRZ low beam, left", Headlight, false, true),
    (0x83, "ZN8_LOW_R", "GR86/BRZ low beam, right", Headlight, false, true),
    (0x84, "ZN8_HIGH_L", "GR86/BRZ high beam, left", Headlight, false, true),
    (0x85, "ZN8_HIGH_R", "GR86/BRZ high beam, right", Headlight, false, true),
    (0x86, "ZN8_PARK_L", "GR86/BRZ parking lamp, left", Headlight, false, true),
    (0x87, "ZN8_PARK_R", "GR86/BRZ parking lamp, right", Headlight, false, true),
    (0x88, "ZN8_TURN_F_L", "GR86/BRZ front turn, left", Indicator, true, false),
    (0x89, "ZN8_TURN_F_R", "GR86/BRZ front turn, right", Indicator, true, false),
    (0x8A, "ZN8_TURN_R_L", "GR86/BRZ rear turn, left", Indicator, true, false),
    (0x8B, "ZN8_TURN_R_R", "GR86/BRZ rear turn, right", Indicator, true, false),
    (0x8C, "ZN8_TAIL_L", "GR86/BRZ taillight, left", Rear, false, true),
    (0x8D, "ZN8_TAIL_R", "GR86/BRZ taillight, right", Rear, false, true),
    (0x8E, "ZN8_BRAKE_L", "GR86/BRZ brake, left", Rear, true, false),
    (0x8F, "ZN8_BRAKE_R", "GR86/BRZ brake, right", Rear, true, false),
    (0x90, "ZN8_BRAKE_C", "GR86/BRZ center brake", Rear, true, false),
    (0x91, "ZN8_REVERSE_L", "GR86/BRZ reverse, left", Rear, true, false),
    (0x92, "ZN8_REVERSE_R", "GR86/BRZ reverse, right", Rear, true, false),
    (0x93, "ZN8_PLATE", "GR86/BRZ license plate", Rear, false, true),

    // BMW FEM lamp functions (DID D542, job LEUCHTEN_FUNKTION). Each lights a
    // group of lamps for a set time, after which the FEM switches it off. The
    // id is FUNCTION_BASE + the function code. This is the only way Strobes
    // drives brake, turn, reverse and hazard lamps: nothing is left held.
    (0xA1, "FN_POSITION", "Position lights (function)", Function, false, false),
    (0xA3, "FN_LOW_BEAM", "Low beams (function)", Function, false, false),
    (0xA4, "FN_DRL", "DRLs (function)", Function, false, false),
    (0xA5, "FN_HIGH_BEAM", "High beams (function)", Function, false, false),
    (0xA6, "FN_TURN_L", "Left turn signals (function)", Function, true, false),
    (0xA7, "FN_TURN_R", "Right turn signals (function)", Function, true, false),
    (0xA8, "FN_FRONT_FOG", "Front fogs (function)", Function, false, false),
    (0xA9, "FN_CORNER_L", "Cornering light, left (function)", Function, false, false),
    (0xAA, "FN_CORNER_R", "Cornering light, right (function)", Function, false, false),
    (0xAC, "FN_BRAKE", "Brake lights (function)", Function, true, false),
    (0xAE, "FN_REAR_FOG", "Rear fogs (function)", Function, false, false),
    (0xAF, "FN_REVERSE", "Reverse lights (function)", Function, true, false),
    (0xB0, "FN_PARKING_L", "Parking light, left (function)", Function, false, false),
    (0xB1, "FN_PARKING_R", "Parking light, right (function)", Function, false, false),
    (0xB2, "FN_HAZARD", "Hazard lights (function)", Function, true, false),
    (0xB3, "FN_INTERIOR", "Interior lights (function)", Function, false, false),
];

/// Lamp-function ids are this plus the FEM function code.
pub const FUNCTION_BASE: u8 = 0xA0;

/// The FEM function code for a lamp-function id.
pub fn function_code(id: u8) -> Option<u8> {
    by_id(id)
        .filter(|lamp| lamp.group == LampGroup::Function)
        .map(|_| id - FUNCTION_BASE)
}

/// Applies an operation to every lamp the module supports.
pub const ALL_LAMPS: u8 = 0xFE;
/// Marks an undefined lamp slot.
pub const INVALID: u8 = 0xFF;

/// Looks up a lamp by its `LAMPNR`.
pub fn by_id(id: u8) -> Option<&'static Lamp> {
    ALL.iter().find(|lamp| lamp.id == id)
}

/// Looks up a lamp by BMW's code, case-insensitively.
pub fn by_code(code: &str) -> Option<&'static Lamp> {
    ALL.iter()
        .find(|lamp| lamp.code.eq_ignore_ascii_case(code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_lamps_resolve_by_id() {
        assert_eq!(by_id(0x01).unwrap().code, "AL_L");
        assert_eq!(by_id(0x30).unwrap().code, "TMS_LEUCHTRING_L");
        assert_eq!(by_id(0x44).unwrap().code, "SST_LED");
    }

    #[test]
    fn gaps_in_the_enumeration_are_absent() {
        // 0x0F, 0x24, 0x25 and 0x3A-0x3F are not defined by BMW.
        for id in [0x0F, 0x24, 0x25, 0x3A, 0x3F] {
            assert!(by_id(id).is_none(), "0x{id:02X} should not be defined");
        }
    }

    #[test]
    fn reserved_values_are_not_real_lamps() {
        assert!(by_id(ALL_LAMPS).is_none());
        assert!(by_id(INVALID).is_none());
    }

    #[test]
    fn codes_resolve_case_insensitively() {
        assert_eq!(by_code("tms_leuchtring_l").unwrap().id, 0x30);
        assert_eq!(by_code("TFL_L").unwrap().id, 0x03);
        assert!(by_code("not_a_lamp").is_none());
    }

    #[test]
    fn ids_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for lamp in ALL {
            assert!(seen.insert(lamp.id), "duplicate id 0x{:02X}", lamp.id);
        }
    }

    #[test]
    fn codes_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for lamp in ALL {
            assert!(seen.insert(lamp.code), "duplicate code {}", lamp.code);
        }
    }

    #[test]
    fn signalling_devices_are_marked_safety_critical() {
        // Turn signals, brake lights and reverse lights are legally regulated.
        for code in ["FRA_V_L", "BL_L", "BL_M", "RFS_L", "FRA_H_R", "WBL_LED"] {
            assert!(
                by_code(code).unwrap().safety_critical,
                "{code} must be safety critical"
            );
        }
    }

    #[test]
    fn safety_critical_lamps_are_never_featured() {
        // Featured lamps are offered up front, so none may be a signalling device.
        for lamp in ALL {
            assert!(
                !(lamp.featured && lamp.safety_critical),
                "{} cannot be both featured and safety critical",
                lamp.code
            );
        }
    }

    #[test]
    fn decorative_outputs_are_featured() {
        for code in ["TFL_L", "TMS_LEUCHTRING_L", "TMS_DESIGN_R", "POL_L", "SL_L", "NSW_L"] {
            assert!(by_code(code).unwrap().featured, "{code} should be featured");
        }
    }

    #[test]
    fn lamp_functions_map_to_fem_codes() {
        assert_eq!(function_code(by_code("FN_BRAKE").unwrap().id), Some(0x0C));
        assert_eq!(function_code(by_code("FN_HAZARD").unwrap().id), Some(0x12));
        assert_eq!(function_code(0x30), None);
        for code in ["FN_BRAKE", "FN_TURN_L", "FN_TURN_R", "FN_REVERSE", "FN_HAZARD"] {
            assert!(by_code(code).unwrap().safety_critical, "{code}");
        }
    }

    #[test]
    fn zn8_research_lamps_resolve() {
        assert_eq!(by_code("ZN8_DRL_L").unwrap().id, 0x80);
        assert!(by_code("ZN8_BRAKE_C").unwrap().safety_critical);
        assert!(by_code("ZN8_DRL_R").unwrap().featured);
    }

    #[test]
    fn taillights_use_inner_outer_names() {
        assert_eq!(by_code("SL_L").unwrap().name, "Outer taillight, left");
        assert_eq!(by_code("SL_2_L").unwrap().name, "Inner taillight, left");
        assert_eq!(by_code("SL_R").unwrap().name, "Outer taillight, right");
        assert_eq!(by_code("SL_2_R").unwrap().name, "Inner taillight, right");
    }
}
