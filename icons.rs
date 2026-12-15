use super::Card;
// UI hints only. Never feed an icon back into identity, OS or access rules.
//
// A name yields at most one icon id. Families are recognised by two short,
// reviewable rules: adjacent token phrases in icons.tsv ("redmi+note") and
// model codes below (RMX####, SM-A/SM-S/SM-X/SM-T, realme <number>).
// This is not a device catalog and never proves a model or an OS: a brand
// word, "android", "windows" or any other generic word stays unmatched.
// The only generic words the table accepts are its own family names: "phone"
// and "iot" stand in their rows as whole tokens, so "Samsung-Phone" and
// "phone-Ани" name the phone family and "iot-hub" the iot family, a longer
// word that merely contains them ("headphones", "pilot") stays unmatched, and
// a name carrying two families ("phone-tablet") still refuses.

/// Glyph for an id. icons.tsv stays the single id -> glyph table.
fn glyph(id:&str)->&'static str {
    for line in include_str!("icons.tsv").lines(){
        let mut fields=line.split('\t');
        if fields.next()==Some(id) {return fields.next().unwrap_or("❔");}
    }
    "❔"
}
fn digits(s:&str)->bool { !s.is_empty() && s.bytes().all(|b|b.is_ascii_digit()) }
/// A model number of the numbered realme line: 1 to 3 digits, no leading zero.
fn number(s:&str)->bool {
    digits(s) && (1..=3).contains(&s.len()) && !s.starts_with('0')
}
fn four(s:&str)->bool { s.len()==4 && digits(s) }
/// realme numbered line: "realme-12-Pro", "realme11" - the brand has to be
/// followed by the model number, so "realme-pad" and "realme-tv" are not phones.
fn realme(tokens:&[&str])->bool {
    tokens.iter().enumerate().any(|(i,t)|{
        t.strip_prefix("realme").is_some_and(|rest|
            if rest.is_empty() {tokens.get(i+1).is_some_and(|n|number(n))} else {number(rest)})
    })
}
/// Samsung code tail: the family letter has to be followed by at least two
/// digits, so "sm-arena", "sm-tablet" and out-of-scope SM-G/SM-N stay neutral.
fn sm(piece:&str)->Option<&'static str> {
    let family=piece.chars().next()?;
    let tail=&piece[family.len_utf8()..];
    let len=tail.bytes().take_while(|b|b.is_ascii_digit()).count();
    if !(2..=3).contains(&len) || tail.len()-len>2 || !tail[len..].bytes().all(|b|b.is_ascii_alphabetic()) {return None;}
    match family {'a'|'s'=>Some("phone"),'x'|'t'=>Some("tablet"),_=>None}
}
/// Model codes on hyphen units, because the word splitter drops the hyphen in
/// "sm-a546b": realme RMX plus exactly four digits, Samsung SM-A/SM-S phones
/// and SM-X/SM-T tablets. "rmx-3081-5555" is not a code: the RMX shape is exact.
fn code(units:&[&str])->Option<&'static str> {
    let mut found:Option<&'static str>=None;
    let mut mark=|id:&'static str| {
        found=match found {Some(prev) if prev!=id=>Some("unknown"),_=>Some(id)};
    };
    for unit in units {
        let pieces:Vec<&str>=unit.split('-').filter(|p|!p.is_empty()).collect();
        if pieces.iter().any(|p|p.strip_prefix("rmx").is_some_and(four)) {mark("phone");}
        if pieces.len()==2 && pieces[0]=="rmx" && four(pieces[1]) {mark("phone");}
        for pair in pieces.windows(2) {
            if pair[0]=="sm" {if let Some(id)=sm(pair[1]) {mark(id);}}
        }
    }
    found
}
/// One table word: a "+" phrase needs adjacent tokens in order, a plain word
/// matches a whole token exactly as before.
fn word_hit(lower:&str,tokens:&[&str],word:&str)->bool {
    match word.split_once('+') {
        Some(_) => {
            let parts:Vec<&str>=word.split('+').collect();
            !parts.iter().any(|p|p.is_empty()) &&
                tokens.windows(parts.len()).any(|w|w==parts.as_slice())
        }
        None => tokens.contains(&word) || lower==word,
    }
}
fn match_name(name:&str)->Option<(&'static str,&'static str)> {
    let lower=name.to_lowercase();
    let tokens:Vec<_>=lower.split(|c:char|!c.is_alphanumeric()).filter(|s|!s.is_empty()).collect();
    let units:Vec<_>=lower.split(|c:char|!c.is_alphanumeric() && c!='-')
        .map(|s|s.trim_matches('-')).filter(|s|!s.is_empty()).collect();
    let mut ids:Vec<&'static str>=Vec::new();
    let mut add=|id:&'static str| {if !ids.contains(&id) {ids.push(id);}};
    for line in include_str!("icons.tsv").lines(){
        let mut fields=line.split('\t');
        let (Some(id),Some(_),Some(words))=(fields.next(),fields.next(),fields.next()) else {continue};
        let id=id.trim();
        if id.is_empty() {continue;}
        if lower==id || words.split_whitespace().any(|w|word_hit(&lower,&tokens,w)) {add(id);}
    }
    if let Some(id)=code(&units) {add(id);}
    if realme(&tokens) {add("phone");}
    // Only absorb the generic TV token in an explicit set-top box phrase.
    if ids.len()==2 && ids.contains(&"tv") && ids.contains(&"box")
        && !tokens.iter().any(|t|matches!(*t,"bravia"|"smarttv"|"телевизор"))
        && tokens.windows(2).any(|p|matches!(p,["fire"|"apple","tv"]|["tv","box"|"stick"])) {
        ids.retain(|id|*id!="tv");
    }
    match *ids.as_slice() {
        [] => None,
        [id] => Some((id,glyph(id))),
        _ => Some(("unknown","❔")),
    }
}
pub(super) fn choice(c:&Card)->(&'static str,&'static str) {
    let choice=if !c.fields[2].is_empty(){match_name(&c.fields[2])}
        else {match_name(&c.fields[0]).or_else(||match_name(c.icon_seed))};
    choice.unwrap_or(("unknown","❔"))
}
pub(super) fn icon(c:&Card)->&'static str {
    choice(c).1
}
pub(super) fn seed(lease:&str,has_hint:bool)->&'static str {
    if has_hint {if let Some((_,kind,_))=super::rules::model(lease){return kind;}}
    match_name(lease).map_or("",|(id,_)|id)
}
#[test]
fn name_icons(){
    use super::{Registry,Row};
    let mut reg=Registry::default();
    let r=Row{zone:"lan",mac:"02:01:02:03:04:05",lease:"Anna-iPhone",..Row::default()};
    for (name,expected) in [("Anna-iPhone","📱"),("MacBook-Pro","💻"),("Fire-TV-Stick","📦"),
        ("BRAVIA-45","📺"),("PlayStation-5","🎮"),("iPad","📲"),("Android","❔"),
        ("notiphone","❔"),("iPhone-iPad","❔"),("SM-X700","📲"),("DESKTOP-01","🖥️")] {
        let c=reg.card(&Row{lease:name,..r.clone()},false);
        assert_eq!(icon(&c),expected,"{name}");assert!(c.fields[2].is_empty());
    }
    reg.edit(&r,0,Some("Анна"));assert_eq!(icon(&reg.card(&r,false)),"📱");
    reg.edit(&r,2,Some("Ноутбук"));assert_eq!(icon(&reg.card(&r,false)),"💻");
    reg.edit(&r,2,None);assert_eq!(icon(&reg.card(&r,false)),"📱");
}
#[cfg(test)]
mod families {
    use super::*;
    use super::super::{Registry,Row};
    fn card(name:&str)->Card {
        Registry::default().card(&Row{zone:"lan",mac:"02:01:02:03:04:05",lease:name,..Row::default()},false)
    }
    fn glyph_of(name:&str)->&'static str {icon(&card(name))}
    fn id_of(name:&str)->&'static str {choice(&card(name)).0}
    // Characteristic families: the name carries the family, not just a brand.
    #[test]
    fn family_names(){
        for (name,expected) in [
            // realme: Narzo line, RMX plus exactly four digits
            ("realme-Narzo-50","📱"),("Narzo-50","📱"),("narzo","📱"),
            ("RMX3081","📱"),("realme-RMX3081","📱"),("RMX-3081","📱"),("rmx3081","📱"),
            // realme numbered line, only in its exact shape
            ("realme-11","📱"),("realme-12-Pro","📱"),("realme-13-5G","📱"),("realme11","📱"),
            ("Realme-9-Pro","📱"),
            // Redmi Note
            ("Redmi-Note-12","📱"),("redmi-note-12-pro","📱"),
            // Samsung SM-A and SM-S phones
            ("SM-A546B","📱"),("SM-S911B","📱"),("net-SM-A515F","📱"),("sm-s23","📱"),
            // tablets: SM-X, SM-T, brand plus pad/tab
            ("SM-X700","📲"),("SM-T500","📲"),("Redmi-Pad-SE","📲"),("realme-Pad","📲"),
            ("Xiaomi-Pad-6","📲"),("MatePad-11","📲"),("Galaxy-Tab-S8","📲"),
            // watches
            ("Galaxy-Watch-6","⌚"),("Mi-Band-7","⌚"),("SmartWatch","⌚"),("часы-кухня","⌚"),
            // set-top boxes
            ("Android-TV","📺"),("Google-TV-HD","📺"),("Mi-Box-S","📦"),("Apple-TV","📦"),
            ("TV-Stick","📦"),("FireTV","📦"),("Chromecast","📦"),("Fire-TV-Stick","📦"),
            // smart devices by name
            ("Shelly-1PM","💡"),("sonoff-th16","💡"),("Tuya-plug-01","💡"),("умный-дом-кухня","💡"),
            // untouched families
            ("BRAVIA-45","📺"),("PlayStation-5","🎮"),("MacBook-Pro","💻"),("DESKTOP-01","🖥️"),
        ] {assert_eq!(glyph_of(name),expected,"{name}");}
    }
    // A single brand, a platform or an OS word proves nothing about the device.
    #[test]
    fn brands_and_platforms_alone_stay_neutral(){
        for name in ["realme","Realme-like","Redmi","Redmi-12C","RedmiBook-14","Xiaomi",
            "Samsung","Galaxy-A54","Galaxy-S8","Galaxy","Android","Windows","Windows-11","Linux",
            "Google","Apple","rmx","RMX","","-","???","  ","Я"] {
            assert_eq!(glyph_of(name),"❔","{name}");
            assert_eq!(id_of(name),"unknown","{name}");
        }
    }
    // The numbered realme line needs a model number right after the brand:
    // pads and TVs of the same brand keep their own icon, other shapes refuse.
    #[test]
    fn realme_number_needs_the_exact_shape(){
        for (name,expected) in [("realme-11","📱"),("realme-12-Pro","📱"),("realme-13-5G","📱"),
            ("realme11","📱"),("realme-pad","📲"),("realme-tv","📺"),("realme-C55","❔"),
            ("realme-2024","❔"),("realme-011","❔"),("realme-1234","❔"),("realme-11x","❔"),
            ("realme-pro","❔"),("realme-narzo-50","📱")] {
            assert_eq!(glyph_of(name),expected,"{name}");
        }
        for name in ["realme-pad","realme-tv","realme-C55","realme-2024"] {
            assert_ne!(id_of(name),"phone","{name}");
        }
    }
    // Codes need their digits and their family letter; other SM-/RMX- words are
    // ordinary hostnames.
    #[test]
    fn partial_and_foreign_codes_stay_neutral(){
        for name in ["SM-A","SM-S","SM-T","SM-X","sm-arena","sm-socks","sm-tab","SM-Tab",
            "sm-x","rmx-lab","RMX308","RMX3081X","RMX30811","rmxx3081","rmx3081x","rmx-3081-5555",
            "SM-G991B","SM-N980F","SM-A12garbage","SM-S123456"] {
            assert_eq!(glyph_of(name),"❔","{name}");
        }
        // "sm-tablet" is a tablet by the plain word, not by the SM- shape.
        assert_eq!(glyph_of("sm-tablet"),"📲");
    }
    // Phrases are ordered adjacent tokens, never a bag of words.
    #[test]
    fn phrases_need_adjacent_tokens(){
        for name in ["note-redmi","redmi-something-note","pad-redmi","tv-fire","box-tv",
            "fire-something-tv","pad-xiaomi","band-mi","дом-умный","tv-android",
            "redmi-not e","note"] {
            let expected=match name {"fire-something-tv"|"tv-fire"|"tv-android"|"box-tv"=>"📺",_=>"❔"};
            assert_eq!(glyph_of(name),expected,"{name}");
        }
    }
    // The plain family words "phone" and "iot" name their family on their own,
    // as a whole token, exactly like the other table words. The brand around
    // them ("Samsung-Phone") and the owner's name ("phone-Ани") do not matter.
    #[test]
    fn phone_and_iot_words_name_their_family(){
        for (name,expected) in [
            ("phone","📱"),("Phone","📱"),("Samsung-Phone","📱"),("phone-Ани","📱"),
            ("My-Phone-2","📱"),("Anna-phone","📱"),("PHONE","📱"),
            ("iot","💡"),("IoT","💡"),("iot-hub","💡"),("iot-sensor","💡"),("IoT-gateway","💡"),
        ] {assert_eq!(glyph_of(name),expected,"{name}");}
        for (name,expected) in [("Samsung-Phone","phone"),("phone-Ани","phone"),
            ("PHONE","phone"),("iot","iot"),("iot-hub","iot"),("IoT-gateway","iot")] {
            assert_eq!(id_of(name),expected,"{name}");
        }
    }
    // Both words are whole tokens, never a substring: a longer word that merely
    // contains "phone" or "iot" proves nothing about the device.
    #[test]
    fn phone_and_iot_stay_whole_tokens(){
        for name in ["notiphone","headphone","headphones","microphone","phones","phonelab",
            "PhoneBook-2","phonex","iotdev","iothub","IoTSense","riot","pilot","patriot","idiot"] {
            assert_eq!(glyph_of(name),"❔","{name}");
            assert_eq!(id_of(name),"unknown","{name}");
        }
    }
    // Short abbreviations stay out on purpose: "tel" names telemetry, telecom
    // and telephone hosts alike, so it proves nothing about the device. This
    // test pins that refusal next to the two words that were accepted.
    #[test]
    fn short_abbreviations_stay_neutral(){
        for name in ["Tel-1","tel","TEL","telco","tele2","telefon","тел","смарт"] {
            assert_eq!(glyph_of(name),"❔","{name}");
            assert_eq!(id_of(name),"unknown","{name}");
        }
    }
    // Two families in one name keep refusing, now symmetrically for both words:
    // "phone-tablet" is no more a tablet than "tablet-phone" is a phone.
    #[test]
    fn phone_and_iot_conflicts_still_refuse(){
        for name in ["phone-tablet","tablet-phone","phone-iot","iot-phone","iot-tv","tv-iot",
            "phone-watch","iot-printer","phone-tablet-tv"] {
            assert_eq!(glyph_of(name),"❔","{name}");
            assert_eq!(id_of(name),"unknown","{name}");
        }
    }
    // Different families in one name still refuse instead of picking one.
    #[test]
    fn conflicts_still_refuse(){
        for name in ["iPhone-iPad","BRAVIA-FireTV","SM-A546B-BRAVIA","SM-A500-SM-T500","SM-X700-iPhone",
            "Redmi-Note-tablet","Shelly-tv","SM-A546B-iPad","RMX3081-Watch","Fire-TV-Printer",
            "RMX3081-TV?"] {
            assert_eq!(glyph_of(name),"❔","{name}");
            assert_eq!(id_of(name),"unknown","{name}");
        }
    }
    // The icon is a hint: no model, no OS, no type is written for the card.
    #[test]
    fn icons_never_claim_model_or_os(){
        let reg=Registry::default();
        let r=Row{zone:"lan",mac:"02:01:02:03:04:05",lease:"Redmi-Note-12",
            vendor:"android-dhcp-13",..Row::default()};
        for extended in [false,true] {
            let c=reg.card(&r,extended);
            assert_eq!(icon(&c),"📱");
            assert_eq!(c.hint,None);
            assert!(c.fields[2].is_empty());
        }
        assert_eq!(reg.card(&r,true).fields[1],"Android");
        // Codes missing from models.tsv stay without a model name or a type.
        for name in ["SM-S911B","RMX3081","realme-12-Pro","Redmi-Note-12"] {
            let c=reg.card(&Row{lease:name,..r.clone()},true);
            assert_eq!(c.hint,None,"{name}");
            assert!(c.fields[2].is_empty(),"{name}");
        }
        // Known codes keep exactly the hint models.tsv gives them: the icon
        // rules add nothing to it.
        for name in ["SM-A546B","SM-X700"] {
            assert_eq!(reg.card(&Row{lease:name,..r.clone()},true).hint,
                crate::rules::model(name).map(|m|m.2),"{name}");
        }
    }
    // Owner labels keep priority over any family rule.
    #[test]
    fn owner_labels_survive_new_families(){
        let mut reg=Registry::default();
        let r=Row{zone:"lan",mac:"02:01:02:03:04:06",lease:"SM-A546B",..Row::default()};
        assert_eq!(icon(&reg.card(&r,false)),"📱");
        assert!(reg.edit(&r,0,Some("Телефон Анны")));
        assert_eq!(icon(&reg.card(&r,false)),"📱");
        assert!(reg.edit(&r,2,Some("Планшет")));
        assert_eq!(icon(&reg.card(&r,false)),"📲");
        assert!(reg.edit(&r,2,Some("Рабочий")));
        assert_eq!(icon(&reg.card(&r,false)),"❔");
        assert!(reg.edit(&r,2,None));
        assert_eq!(icon(&reg.card(&r,false)),"📱");
        assert!(reg.edit(&r,0,None));
        assert_eq!(icon(&reg.card(&r,false)),"📱");
    }
    // Ids stay inside the stored list, so an existing override still loads.
    #[test]
    fn ids_stay_in_the_stored_list(){
        let mut lines=0;
        for line in include_str!("icons.tsv").lines(){
            let id=line.split('\t').next().unwrap_or("");
            assert!(super::super::store::ICONS.contains(&id),"{line}");
            lines+=1;
        }
        assert_eq!(lines,12);
        for name in ["Redmi-Note-12","SM-X700","Shelly-1PM","Fire-TV-Stick","realme-12-Pro"] {
            assert!(super::super::store::ICONS.contains(&id_of(name)),"{name}");
        }
    }
    // The table stays a short, lowercase, three column lookup.
    #[test]
    fn icon_table_is_well_formed(){
        let mut ids=std::collections::BTreeSet::new();
        for line in include_str!("icons.tsv").lines(){
            let mut fields=line.split('\t');
            let (id,glyph,words)=(fields.next().unwrap_or(""),fields.next().unwrap_or(""),fields.next().unwrap_or(""));
            assert!(fields.next().is_none(),"{line}");
            assert!(!id.is_empty() && !glyph.is_empty() && !words.is_empty(),"{line}");
            assert!(!glyph.contains(char::is_whitespace),"{line}");
            assert_eq!(words,words.to_lowercase(),"{line}");
            assert!(ids.insert(id.to_owned()),"{line}");
            for word in words.split_whitespace(){
                assert!(!word.starts_with('+') && !word.ends_with('+') && !word.contains("++"),"{line}");
            }
        }
        assert_eq!(ids.len(),12);
    }
}
