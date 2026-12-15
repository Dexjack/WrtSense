use super::{Card,Row};
// Only evaluate current, unambiguously bound DHCP evidence. No external lookups.
pub(super) fn classify(r:&Row,c:&mut Card) {
    // No validated option 55 rule yet. Malformed 55 cannot invalidate option 60.
    let family=match r.vendor {
        "MSFT 5.0"=>"Windows",
        s if s.strip_prefix("android-dhcp-").is_some_and(|x|
            (1..=2).contains(&x.len()) && x.bytes().all(|b|b.is_ascii_digit()) && !x.starts_with('0'))=>"Android",
        _=>return,
    };
    if let Some((os,kind,_))=model(r.lease) {
        if family!=os {c.hint=None;return;}
        c.fields[2]=kind.to_owned();
        c.sources[2]=format!("Вероятно: имя DHCP {} и DHCP 60 ({family})",r.lease);
    }
    c.fields[1]=family.into();
    c.sources[1]=format!("Вероятно: DHCP 60 ({})",r.vendor);
}
#[cfg(test)]
mod tests {
    use super::super::*;
    fn sample(host:&str, vendor:&str)->Card {
        Registry::default().card(&Row { zone:"lan",mac:"02:01:02:03:04:05",
            lease:host,vendor,..Row::default() },true)
    }
    #[test] fn model_needs_matching_family(){
        for (host,kind) in [("sm-a546b","Телефон"),("SM-X700","Планшет")] {
            let card=sample(host,"android-dhcp-13");
            assert_eq!(card.fields[2],kind);
            assert!(!card.sources[2].is_empty());
            assert_eq!(sample(host,"").fields[2],"");
            assert_eq!(sample(host,"MSFT 5.0").fields[1..],["",""]);
        }
        for h in ["my-SM-X700","SM-X700.tv","TV","GoogleCast","phone"] {
            assert_eq!(sample(h,"android-dhcp-12").fields[2],"");
        }
    }
    #[test] fn malformed_prl_is_not_an_os_signal(){
        let row=Row{zone:"lan",mac:"02:01:02:03:04:05",vendor:"MSFT 5.0",prl:"1,999",..Row::default()};
        assert_eq!(Registry::default().card(&row,true).fields[1],"Windows");
    }
    #[test] fn windows_not_desktop(){
        assert_eq!(sample("DESKTOP-01","MSFT 5.0").fields[1..],["Windows",""]);
    }
}
#[test]
fn first_render(){
    let mut reg=super::Registry::default();
    let r=Row{zone:"lan",mac:"02:01:02:03:04:05",lease:"gpj41",..Row::default()};
    let first=reg.card(&r,false);
    assert_eq!(first.hint,Some("Google Pixel 8"));
    assert_eq!(first.fields,["gpj41","",""]);
    assert!(reg.edit(&r,0,Some("Мой телефон")));
    assert_eq!(reg.card(&r,false).fields[0],"Мой телефон");
    assert_eq!(reg.card(&Row{vendor:"MSFT 5.0",..r.clone()},true).hint,None);
    for name in ["GPJ41-Pro","*","?","my-GPJ41","GPJ-41"]{
        assert_eq!(reg.card(&Row{lease:name,..r.clone()},false).hint,None);
    }
}
// A code is a hint, not a confirmed identity. Reject duplicate mappings.
pub(super) fn model(code:&str)->Option<(&'static str,&'static str,&'static str)>{
    let mut matched=None;
    for line in include_str!("models.tsv").lines(){
        let mut cols=line.split('\t');
        if !cols.next()?.eq_ignore_ascii_case(code){continue;}
        if matched.is_some(){return None;}
        let (os,kind,_url,name)=(cols.next()?,cols.next()?,cols.next()?,cols.next()?);
        matched=Some((os,kind,name));
    }
    matched
}
