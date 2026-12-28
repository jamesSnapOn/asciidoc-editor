//! Names that a computer takes for the same file, although they aren't written
//! the same.
use std::{collections::HashMap, sync::LazyLock};

/// Accents, each with the letters that it's used on. After each letter comes
/// the same letter with its accent. Only small letters are needed.
#[rustfmt::skip]
const ACCENTS: [(char, &str); 27] = [
    ('\u{300}', "aàeèiìoòuùüǜnǹеѐиѝēḕōṑwẁâầăằêềôồơờưừyỳ"),
    ('\u{301}', "aáeéiíoóuúyýcćlĺnńrŕsśzźüǘgǵåǻæǽøǿ¨΅ϊΐαάεέηήιίϋΰοόυύωώϒϓгѓкќçḉēḗïḯkḱmḿõṍōṓpṕũṹwẃâấăắêếôốơớưứ"),
    ('\u{302}', "aâeêiîoôuûcĉgĝhĥjĵsŝwŵyŷzẑạậẹệọộ"),
    ('\u{303}', "aãnñoõiĩuũvṽâẫăẵeẽêễôỗơỡưữyỹ"),
    ('\u{304}', "aāeēiīoōuūüǖäǟȧǡæǣǫǭöȫõȭȯȱyȳиӣуӯgḡḷḹṛṝ"),
    ('\u{306}', "aăeĕgğiĭoŏuŭийуўжӂаӑеӗȩḝạặ"),
    ('\u{307}', "cċeėgġzżaȧoȯbḃdḋfḟhḣmṁnṅpṗrṙsṡśṥšṧṣṩtṫwẇxẋyẏſẛ"),
    ('\u{308}', "aäeëiïoöuüyÿιϊυϋϒϔеёіїаӓәӛжӝзӟиӥоӧөӫэӭуӱчӵыӹhḧõṏūṻwẅxẍtẗ"),
    ('\u{309}', "aảâẩăẳeẻêểiỉoỏôổơởuủưửyỷ"),
    ('\u{30a}', "aåuůwẘyẙ"),
    ('\u{30b}', "oőuűуӳ"),
    ('\u{30c}', "cčdďeělľnňrřsštťzžaǎiǐoǒuǔüǚgǧkǩʒǯjǰhȟ"),
    ('\u{30f}', "aȁeȅiȉoȍrȑuȕѵѷ"),
    ('\u{311}', "aȃeȇiȋoȏrȓuȗ"),
    ('\u{31b}', "oơuư"),
    ('\u{323}', "bḅdḍhḥkḳlḷmṃnṇrṛsṣtṭvṿwẉzẓaạeẹiịoọơợuụưựyỵ"),
    ('\u{324}', "uṳ"),
    ('\u{325}', "aḁ"),
    ('\u{326}', "sștț"),
    ('\u{327}', "cçgģkķlļnņrŗsştţeȩdḑhḩ"),
    ('\u{328}', "aąeęiįuųoǫ"),
    ('\u{32d}', "dḓeḙlḽnṋtṱuṷ"),
    ('\u{32e}', "hḫ"),
    ('\u{330}', "eḛiḭuṵ"),
    ('\u{331}', "bḇdḏkḵlḻnṉrṟtṯzẕhẖ"),
    ('\u{3099}', "かがきぎくぐけげこごさざしじすずせぜそぞただちぢつづてでとどはばひびふぶへべほぼうゔゝゞカガキギクグケゲコゴサザシジスズセゼソゾタダチヂツヅテデトドハバヒビフブヘベホボウヴワヷヰヸヱヹヲヺヽヾ"),
    ('\u{309a}', "はぱひぴふぷへぺほぽハパヒピフプヘペホポ"),
];

static PARTS: LazyLock<HashMap<char, (char, char)>> = LazyLock::new(|| {
    let mut parts = HashMap::new();
    for (accent, letters) in ACCENTS {
        let mut letters = letters.chars();
        while let (Some(letter), Some(whole)) = (letters.next(), letters.next()) {
            parts.insert(whole, (letter, accent));
        }
    }
    parts
});

/// The same for all names that differ only in capital letters, or in whether
/// an accent is a character of its own. Macs and Windows open a file by any of
/// the first kind, and Macs also by any of the second.
pub(super) fn folded(name: &str) -> String {
    let mut all = String::with_capacity(name.len());
    for letter in name.chars().flat_map(char::to_lowercase) {
        take_apart(letter, &mut all);
    }
    all
}

fn take_apart(letter: char, all: &mut String) {
    match PARTS.get(&letter) {
        Some(&(rest, accent)) => {
            take_apart(rest, all);
            all.push(accent);
        }
        None => all.push(letter),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_the_same_file_fold_to_the_same() {
        for (one, other) in [
            ("Parts/Översikt.adoc", "parts/o\u{308}versikt.ADOC"),
            ("RÉSUMÉ.txt", "Re\u{301}sume\u{301}.txt"),
            ("Tiếng Việt.ad", "tie\u{302}\u{301}ng vie\u{323}\u{302}t.ad"),
            ("ガイド.asc", "カ\u{3099}イド.asc"),
            ("Й.asciidoc", "и\u{306}.asciidoc"),
        ] {
            assert_eq!(folded(one), folded(other), "{one}");
        }
        for (one, other) in [
            ("a.adoc", "å.adoc"),
            ("a.adoc", "a.asc"),
            ("o\u{308}.txt", "o\u{30b}.txt"),
            ("a/b.txt", "a b.txt"),
        ] {
            assert_ne!(folded(one), folded(other), "{one}");
        }
    }
}
