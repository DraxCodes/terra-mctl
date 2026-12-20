//! Calibrated aviation operator palettes in sRGB, compiled to linear paint reflectance.
//! Values are tuned for Cook-Torrance GGX PBR + ACES tonemapping so fuselage enamels read
//! as authentic aerospace polyurethane coatings rather than oversaturated plastic.
use super::WireframeKind::{self, *};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq)]
pub struct AircraftLiveryUniforms {
    pub upper: [f32; 4],
    pub belly: [f32; 4],
    pub tail: [f32; 4],
    pub cowl: [f32; 4],
    pub stripe: [f32; 4],
}

// Physically calibrated aviation whites, bare-aluminum silvers, and core enamel pigments.
const WHITE: u32 = 0xe9edf2;
const WARM_WHITE: u32 = 0xedeae2;
const SILVER: u32 = 0xb5bec8;
const NAVY: u32 = 0x16325e;
const CRIMSON: u32 = 0xc42838;

const fn channel(byte: u32) -> f32 {
    // Cubic sRGB-to-linear transfer, evaluated at compile time.
    let v = (byte & 255) as f32 / 255.;
    v * (v * (v * 0.305306 + 0.682171) + 0.012523)
}

const fn rgb(c: u32) -> [f32; 4] {
    [channel(c >> 16), channel(c >> 8), channel(c), 1.]
}

const fn paint(
    upper: u32,
    belly: u32,
    tail: u32,
    cowl: u32,
    stripe: u32,
) -> AircraftLiveryUniforms {
    AircraftLiveryUniforms {
        upper: rgb(upper),
        belly: rgb(belly),
        tail: rgb(tail),
        cowl: rgb(cowl),
        stripe: rgb(stripe),
    }
}

// ICAO prefix, operator name fragment, calibrated 5-zone paint scheme.
// Short names (<= 3 chars) match whole words only.
#[rustfmt::skip]
const AIRLINES: &[(&str, &str, AircraftLiveryUniforms)] = &[
    // Europe
    ("BAW", "British Airways", paint(WHITE, 0x182b56, CRIMSON, NAVY, 0xa81d34)),
    ("RYR", "Ryanair",         paint(WHITE, 0x15346e, 0x15346e, 0x15346e, 0xe5b93a)),
    ("EZY", "easyJet",         paint(WHITE, 0xdf6418, 0xdf6418, 0xdf6418, WHITE)),
    ("DLH", "Lufthansa",       paint(WHITE, WHITE,    0x0d2146, WHITE,    0x162b52)),
    ("AFR", "Air France",      paint(WHITE, WHITE,    NAVY,     WHITE,    CRIMSON)),
    ("KLM", "KLM",             paint(0x1f99ca, WHITE, 0x1f99ca, WHITE,    NAVY)),
    ("EXS", "Jet2",            paint(SILVER, WHITE,   CRIMSON,  CRIMSON,  CRIMSON)),
    ("TOM", "TUI",             paint(0x82c0db, WHITE, 0x61a8cc, 0x5ab0d4, CRIMSON)),
    ("VIR", "Virgin Atlantic", paint(0xd6dae0, SILVER, 0xb2162f, 0xb2162f, 0x5d2448)),
    ("EIN", "Aer Lingus",      paint(WHITE, WHITE,    0x12665e, 0x146c60, 0x62aa49)),
    ("SAS", "Scandinavian",    paint(WHITE, SILVER,   0x1b409c, 0x2d6da8, NAVY)),
    ("NAX", "Norwegian",       paint(WHITE, WHITE,    0xc4243b, WHITE,    0x18345e)),
    ("WZZ", "Wizz",            paint(WHITE, 0xb81a72, 0x5e307d, 0xb81a72, 0x682c7a)),
    ("VLG", "Vueling",         paint(WHITE, SILVER,   0xe2b824, 0xe2b824, 0x5e6670)),
    ("IBE", "Iberia",          paint(WHITE, WHITE,    CRIMSON,  CRIMSON,  0xe09b28)),
    ("SWR", "Swiss",           paint(WHITE, WHITE,    0xc91a2c, WHITE,    CRIMSON)),
    ("AUA", "Austrian",        paint(WHITE, WHITE,    CRIMSON,  WHITE,    0x5ba3c6)),
    ("TAP", "TAP",             paint(WHITE, WHITE,    0x6fa638, CRIMSON,  0xc21c38)),
    ("FIN", "Finnair",         paint(WHITE, WHITE,    0x152754, WHITE,    0x27407a)),
    ("ICE", "Icelandair",      paint(WHITE, 0x172b54, 0x172b54, 0x172b54, 0xd9a832)),
    ("LOT", "LOT Polish",      paint(WHITE, WHITE,    0x182d5e, WHITE,    0x23448a)),
    ("AEE", "Aegean",          paint(WHITE, 0x19315e, 0x19315e, 0x19315e, 0x7699c2)),
    ("ITY", "ITA Airways",     paint(0x1f5ca8, 0x16427a, 0x1f5ca8, 0x1f5ca8, 0xb82436)),
    // North America
    ("UAL", "United",          paint(WHITE, SILVER,   0x12549a, 0x12549a, 0x4396cc)),
    ("DAL", "Delta",           paint(WHITE, 0x18284a, 0x992038, 0x18284a, CRIMSON)),
    ("AAL", "American",        paint(0xc5cbd2, SILVER, CRIMSON, SILVER,   NAVY)),
    ("SWA", "Southwest",       paint(0x32449e, 0xc42834, 0xe4b838, 0x32449e, 0xe4b838)),
    ("ACA", "Air Canada",      paint(WHITE, 0x1c2028, 0x1c2028, 0x1c2028, 0xc82538)),
    ("JBU", "JetBlue",         paint(WHITE, 0x13305e, 0x13305e, 0x13305e, 0x3b8ec4)),
    ("ASA", "Alaska",          paint(WHITE, 0x153c5e, 0x153c5e, 0x153c5e, 0x4ca64a)),
    ("NKS", "Spirit",          paint(0xe6c328, 0xe6c328, 0x22252b, 0xe6c328, 0x22252b)),
    ("FFT", "Frontier",        paint(WHITE, WHITE,    0x2a7a42, WHITE,    0x2a7a42)),
    ("WJA", "WestJet",         paint(WHITE, 0x124c66, 0x124c66, 0x124c66, 0x3ca39a)),
    ("AMX", "Aeromexico",      paint(WHITE, 0x162b54, 0x162b54, 0x162b54, 0xb82438)),
    // South & Central America
    ("LAN", "LATAM",           paint(WHITE, 0x241d5c, 0x241d5c, WHITE,    0xd4384e)),
    ("AVA", "Avianca",         paint(WHITE, WHITE,    0xc42232, 0xc42232, 0xc42232)),
    ("GLO", "GOL",             paint(WHITE, WHITE,    0xdf6820, 0xdf6820, 0x8e96a0)),
    // Middle East & Africa
    ("UAE", "Emirates",        paint(WHITE, WHITE,    CRIMSON,  WHITE,    0xb08c46)),
    ("QTR", "Qatar",           paint(0xdcddde, WHITE, 0x621c3a, SILVER,   0x621c3a)),
    ("THY", "Turkish",         paint(WHITE, WHITE,    0xc91f30, WHITE,    NAVY)),
    ("ETD", "Etihad",          paint(WARM_WHITE, 0xd0bc9a, 0x926d3d, WARM_WHITE, 0xb88b44)),
    ("SVA", "Saudia",          paint(WARM_WHITE, 0xd9ccb2, 0x175a3c, 0x175a3c, 0x175a3c)),
    ("ELY", "El Al",           paint(WHITE, SILVER,   0x1b468c, WHITE,    0x4676ba)),
    ("ETH", "Ethiopian",       paint(WHITE, WHITE,    0x2c7c3e, WHITE,    0xd9a828)),
    ("KQA", "Kenya Airways",   paint(WHITE, WHITE,    0xb6202e, WHITE,    0x2c6e3c)),
    ("SAA", "South African",   paint(WHITE, SILVER,   0x183c72, WHITE,    0xc89a28)),
    ("MSR", "EgyptAir",        paint(WHITE, 0x183c72, 0x183c72, 0x183c72, 0x4a7eb8)),
    // Asia-Pacific
    ("SIA", "Singapore",       paint(WHITE, SILVER,   0x162746, WHITE,    0xd49f42)),
    ("ANA", "All Nippon",      paint(WHITE, SILVER,   0x143e8a, WHITE,    0x1b90c8)),
    ("JAL", "Japan Airlines",  paint(WHITE, WHITE,    0xad1d2f, WHITE,    0x2c2e38)),
    ("QFA", "Qantas",          paint(WHITE, SILVER,   0xcf1c2a, WHITE,    CRIMSON)),
    ("AIC", "Air India",       paint(WHITE, 0x6b1d38, 0xb82436, 0xb82436, 0xc8963e)),
    ("KAL", "Korean Air",      paint(0x5ea6cf, SILVER, 0x5ea6cf, 0x5ea6cf, 0xc82434)),
    ("CPA", "Cathay Pacific",  paint(WHITE, SILVER,   0x135d54, WHITE,    0x135d54)),
    ("CSN", "China Southern",  paint(WHITE, 0x2674b8, 0x2674b8, 0x2674b8, 0xc82638)),
    ("CCA", "Air China",       paint(WHITE, SILVER,   0xb82230, WHITE,    0x225496)),
    ("CES", "China Eastern",   paint(WHITE, WHITE,    0xb82434, WHITE,    0x1c3d7a)),
    ("EVA", "EVA Air",         paint(WHITE, 0x1d6842, 0x1d6842, WHITE,    0xd86e28)),
    ("ANZ", "Air New Zealand", paint(WHITE, 0x1e2228, 0x1e2228, 0x1e2228, 0x28969e)),
    ("THA", "Thai Airways",    paint(WHITE, SILVER,   0x582476, WHITE,    0xd48c2c)),
    // Global Cargo
    ("FDX", "FedEx",           paint(WHITE, SILVER,   0x491c7d, 0x491c7d, 0xd8621c)),
    ("UPS", "United Parcel",   paint(WHITE, 0x352019, 0x352019, 0x352019, 0xd9a224)),
    ("DHL", "DHL",             paint(0xe2b824, 0xe2b824, CRIMSON, 0xe2b824, CRIMSON)),
];

fn prefix(value: &str, token: &str) -> bool {
    value
        .get(..token.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(token))
}

fn contains_name(value: &str, token: &str) -> bool {
    value
        .as_bytes()
        .windows(token.len())
        .enumerate()
        .any(|(i, w)| {
            w.eq_ignore_ascii_case(token.as_bytes())
                && (token.len() > 3
                    || ((i == 0 || !value.as_bytes()[i - 1].is_ascii_alphanumeric())
                        && !value
                            .as_bytes()
                            .get(i + token.len())
                            .is_some_and(u8::is_ascii_alphanumeric)))
        })
}

/// No heap allocation or case-conversion buffers. Resolve on metadata changes.
/// Rescue overrides military, then military overrides scheduled airlines.
pub fn resolve_aircraft_livery(
    callsign: &str,
    operator: &str,
    is_military: bool,
    kind: WireframeKind,
) -> AircraftLiveryUniforms {
    let call = callsign.trim();
    let op = operator.trim();
    let service = |code: &str, name: &str| prefix(call, code) || contains_name(op, name);
    if service("SAR", "search and rescue")
        || service("CGX", "coast guard")
        || service("RSC", "coastguard")
        || prefix(call, "USCG")
        || prefix(call, "COAST")
        || contains_name(op, "SAR")
        || prefix(call, "RESCUE")
    {
        return paint(WHITE, 0xd84e24, 0xd84e24, WHITE, NAVY);
    }
    if service("HLE", "air ambulance")
        || service("EMS", "EMS")
        || service("HEMS", "medical")
        || contains_name(op, "HEMS")
    {
        return paint(0xe5c528, CRIMSON, CRIMSON, 0xe5c528, WHITE);
    }
    if service("POL", "police") || service("NPAS", "law enforcement") {
        return paint(0xe2cc38, NAVY, NAVY, NAVY, WHITE);
    }
    if matches!(kind, MilitaryAwacs | MilitaryAwacsWedgetail) || service("NATO", "AWACS") {
        return paint(0xb8c0c7, 0x98a2aa, 0x98a2aa, 0x848b94, NAVY);
    }
    if service("TEXACO", "tanker")
        || prefix(call, "TANKER")
        || prefix(call, "SHELL")
        || prefix(call, "ARCO")
    {
        return paint(0x929aa1, 0x747c84, 0x646b70, 0x7a848c, 0x525a61);
    }
    if kind == MilitaryBomberB2 {
        return paint(0x424852, 0x333842, 0x424852, 0x383e45, 0x3c4249);
    }
    if kind == HeliChinook || is_military && matches!(kind, HeliUtility | MilitaryTransportC130) {
        return paint(0x555f45, 0x414734, 0x50563f, 0x383e2e, 0x2f3426);
    }
    if is_military
        || matches!(
            kind,
            FighterF35
                | FighterF22
                | FighterF16
                | FighterF15
                | FighterF18
                | FighterTyphoon
                | MilitaryUavReaper
                | MilitaryUavGlobalHawk
                | MilitaryTransportC17
                | MilitaryTransportA400M
                | MilitaryTransportC130
        )
    {
        return paint(0x747f89, 0x919ba2, 0x606b77, 0x656f79, 0x56626b);
    }
    // Prefer ICAO callsign over free-form operator, longest name over shorter fragments.
    if let Some((_, _, p)) = AIRLINES.iter().find(|(code, _, _)| prefix(call, code)) {
        return *p;
    }
    if let Some((_, _, p)) = AIRLINES
        .iter()
        .filter(|(code, name, _)| contains_name(op, name) || contains_name(op, code))
        .max_by_key(|(_, name, _)| name.len())
    {
        return *p;
    }
    if matches!(kind, GeneralAviationProp | HeliUtility | BusinessJet) {
        paint(WHITE, SILVER, NAVY, WHITE, 0x286fa2)
    } else {
        paint(WHITE, SILVER, 0x647a94, WHITE, 0x537088)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_catalog_entries_resolve_by_callsign_and_operator() {
        assert!(AIRLINES.len() >= 48, "Expected >= 48 airlines, got {}", AIRLINES.len());
        for &(code, name, p) in AIRLINES {
            for (call, op) in [
                (format!(" {}012", code.to_lowercase()), String::new()),
                (String::new(), name.to_lowercase()),
            ] {
                assert_eq!(
                    resolve_aircraft_livery(&call, &op, false, Boeing737),
                    p,
                    "{code} / {name}"
                );
            }
        }
        assert_eq!(
            resolve_aircraft_livery("BAW1", "Air Canada", false, Boeing737),
            AIRLINES[0].2
        );
    }

    #[test]
    fn special_schemes_are_distinct() {
        let mut schemes = Vec::new();
        for (call, op, mil, k) in [
            ("", "", false, GeneralAviationProp),
            ("", "", false, Boeing737),
            ("SAR1", "", true, HeliUtility),
            ("", "Air Ambulance", false, HeliUtility),
            ("", "Police", false, HeliUtility),
            ("", "", true, HeliUtility),
            ("", "", true, FighterF16),
            ("", "", true, MilitaryAwacs),
            ("TEXACO1", "", true, Boeing757),
            ("", "", true, MilitaryBomberB2),
        ] {
            let p = resolve_aircraft_livery(call, op, mil, k);
            assert!(!schemes.contains(&p));
            schemes.push(p);
        }
    }
}
