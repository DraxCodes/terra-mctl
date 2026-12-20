//! Operator palettes are approximations in sRGB, compiled to linear paint colours.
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

const WHITE: u32 = 0xf5f7fa;
const SILVER: u32 = 0xbac3cd;
const BLUE: u32 = 0x133266;
const RED: u32 = 0xd82337;

const fn channel(byte: u32) -> f32 {
    // Cubic sRGB approximation, evaluated at compile time.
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

// ICAO prefix, operator name fragment, paint zones. Short names match whole words.
#[rustfmt::skip]
const AIRLINES:&[(&str,&str,AircraftLiveryUniforms)] = &[
    ("BAW","British Airways",paint(WHITE,0x172c61,RED,BLUE,0xb41532)),
    ("RYR","Ryanair",paint(WHITE,BLUE,BLUE,BLUE,0xffc933)),
    ("EZY","easyJet",paint(WHITE,0xff6600,0xff6600,0xff6600,WHITE)),
    ("UAE","Emirates",paint(WHITE,WHITE,RED,WHITE,0xb99345)),
    ("DLH","Lufthansa",paint(WHITE,WHITE,0x071b42,WHITE,0x10204a)),
    ("AFR","Air France",paint(WHITE,WHITE,BLUE,WHITE,RED)),
    ("KLM","KLM",paint(0x03a9df,WHITE,0x03a9df,WHITE,BLUE)),
    ("UAL","United",paint(WHITE,SILVER,0x0056a8,0x0056a8,0x42a6df)),
    ("DAL","Delta",paint(WHITE,0x16264c,0xa21936,0x16264c,RED)),
    ("AAL","American",paint(0xcad0d6,SILVER,RED,SILVER,BLUE)),
    ("SWA","Southwest",paint(0x3644b0,RED,0xfdc82f,0x3644b0,0xffc932)),
    ("EXS","Jet2",paint(SILVER,WHITE,RED,RED,RED)),
    ("TOM","TUI",paint(0x8acfea,WHITE,0x67badf,0x60c2e9,RED)),
    ("QTR","Qatar",paint(0xe1e3e4,WHITE,0x671639,SILVER,0x671639)),
    ("THY","Turkish",paint(WHITE,WHITE,0xdd1126,WHITE,BLUE)),
    ("SIA","Singapore",paint(WHITE,SILVER,0x132547,WHITE,0xe4aa43)),
    ("ANA","All Nippon",paint(WHITE,SILVER,0x063991,WHITE,0x009edd)),
    ("JAL","Japan Airlines",paint(WHITE,WHITE,0xb81429,WHITE,0x262733)),
    ("QFA","Qantas",paint(WHITE,SILVER,0xe70013,WHITE,RED)),
    ("FDX","FedEx",paint(WHITE,SILVER,0x4d148c,0x4d148c,0xff6600)),
    ("UPS","United Parcel",paint(WHITE,0x351c15,0x351c15,0x351c15,0xffb500)),
    ("DHL","DHL",paint(0xffcc00,0xffcc00,RED,0xffcc00,RED)),
    ("ETD","Etihad",paint(0xede1cf,0xd7c39f,0x9a723c,0xede1cf,0xc79442)),
    ("VIR","Virgin Atlantic",paint(0xdcdfe5,SILVER,0xc00228,0xc00228,0x64204b)),
    ("EIN","Aer Lingus",paint(WHITE,WHITE,0x006e65,0x007466,0x69bb47)),
    ("SAS","Scandinavian",paint(WHITE,SILVER,0x143dae,0x2c76b9,BLUE)),
    ("NAX","Norwegian",paint(WHITE,WHITE,0xd51a38,WHITE,0x143260)),
    ("WZZ","Wizz",paint(WHITE,0xcf0077,0x652d88,0xcf0077,0x702682)),
    ("VLG","Vueling",paint(WHITE,SILVER,0xffca05,0xffca05,0x616974)),
    ("IBE","Iberia",paint(WHITE,WHITE,RED,RED,0xffaa18)),
    ("SWR","Swiss",paint(WHITE,WHITE,0xe00c22,WHITE,RED)),
    ("AUA","Austrian",paint(WHITE,WHITE,RED,WHITE,0x61b4d9)),
    ("TAP","TAP",paint(WHITE,WHITE,0x79b52e,RED,0xd70835)),
    ("ACA","Air Canada",paint(WHITE,0x141820,0x141820,0x141820,0xe01d31)),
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
        return paint(WHITE, 0xff5522, 0xff5522, WHITE, BLUE);
    }
    if service("HLE", "air ambulance")
        || service("EMS", "EMS")
        || service("HEMS", "medical")
        || contains_name(op, "HEMS")
    {
        return paint(0xffda16, RED, RED, 0xffda16, WHITE);
    }
    if service("POL", "police") || service("NPAS", "law enforcement") {
        return paint(0xfbe335, BLUE, BLUE, BLUE, WHITE);
    }
    if matches!(kind, MilitaryAwacs | MilitaryAwacsWedgetail) || service("NATO", "AWACS") {
        return paint(0xbfc6cc, 0x9ca6ae, 0x9ca6ae, 0x888f98, BLUE);
    }
    if service("TEXACO", "tanker")
        || prefix(call, "TANKER")
        || prefix(call, "SHELL")
        || prefix(call, "ARCO")
    {
        return paint(0x979fa5, 0x777e86, 0x666d72, 0x7e8890, 0x545c63);
    }
    if kind == MilitaryBomberB2 {
        return paint(0x434953, 0x343943, 0x434953, 0x393f45, 0x3c4249);
    }
    if kind == HeliChinook || is_military && matches!(kind, HeliUtility | MilitaryTransportC130) {
        return paint(0x566044, 0x424833, 0x51573e, 0x393f2d, 0x303425);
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
        return paint(0x747f89, 0x939da4, 0x606b78, 0x656f79, 0x56626b);
    }
    // Prefer ICAO callsign over free-form operator, longest name over "United".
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
        paint(WHITE, SILVER, BLUE, WHITE, 0x2571a8)
    } else {
        paint(WHITE, SILVER, 0x687e98, WHITE, 0x55748c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_catalog_entries_resolve_by_callsign_and_operator() {
        assert_eq!(AIRLINES.len(), 34);
        for &(code, name, p) in AIRLINES {
            for (call, op) in [
                (format!(" {}012", code.to_lowercase()), String::new()),
                (String::new(), name.to_lowercase()),
            ] {
                assert_eq!(
                    resolve_aircraft_livery(&call, &op, false, Boeing737),
                    p,
                    "{code}"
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
