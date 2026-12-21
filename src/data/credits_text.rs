// data/credits_text.rs — chargement des textes de crédits (`credits.json`,
// `end.txt`, `postcredits.txt`), générateur Java du token obfusqué, décodage
// des codes de couleur legacy et retour à la ligne à 256 px (`Font.split`).
// Extrait de l'ancien `src/credits.rs`.
//
// Contenu : `assets/minecraft/texts/credits.json` (sections → titres → noms) et, en
// mode poème, `end.txt` / `postcredits.txt` (retour à la ligne à 256 px, comme
// `Font.split`, et `PLAYERNAME` remplacé).
//
// Convention de style des lignes (`Vec<String>`) : les lignes produites par
// `load_credits`/`load_poem` portent un code legacy Minecraft en préfixe
// (§e = jaune centré, §7 = gris, §f = blanc, §2/§3… = couleurs du poème).
// `draw_credits` (ui::screens::credits) interprète ces codes (couleur du premier
// code de la ligne ; centrage si jaune ou si la ligne vaut « ============ »),
// comme le fait `StringDecomposer` côté Java.

use serde::Deserialize;

/// Séparateur de section (`WinScreen.SECTION_HEADING`, centré blanc).
pub const SECTION_HEADING: &str = "============";

/// Préfixe des noms (`WinScreen.NAME_PREFIX` : 11 espaces).
const NAME_PREFIX: &str = "           ";

/// Token obfusqué des fichiers poème (`WinScreen.OBFUSCATE_TOKEN`).
const OBFUSCATE_TOKEN: &str = "§f§k§a§b";

const CREDITS_PATH: &str = "assets/minecraft/texts/credits.json";
const END_PATH: &str = "assets/minecraft/texts/end.txt";
const POSTCREDITS_PATH: &str = "assets/minecraft/texts/postcredits.txt";

// ────────────────────────────── Chargement ───────────────────────────────────

#[derive(Deserialize)]
struct RawSection {
    #[serde(default)]
    section: String,
    #[serde(default)]
    disciplines: Vec<RawDiscipline>,
}

#[derive(Deserialize)]
struct RawDiscipline {
    #[serde(default)]
    discipline: String,
    #[serde(default)]
    titles: Vec<RawTitle>,
}

#[derive(Deserialize)]
struct RawTitle {
    #[serde(default)]
    title: String,
    #[serde(default)]
    names: Vec<String>,
}

/// Lit `assets/minecraft/texts/credits.json` et produit les lignes de crédits
/// (`WinScreen.addCreditsFile`) : séparateur + section en jaune centrés, discipline
/// en jaune centrée, titre en gris, noms en blanc préfixés de 11 espaces.
/// Repli : `Vec` vide si le fichier est absent ou illisible.
pub fn load_credits() -> Vec<String> {
    let Ok(data) = std::fs::read_to_string(CREDITS_PATH) else {
        return Vec::new();
    };
    let Ok(sections) = serde_json::from_str::<Vec<RawSection>>(&data) else {
        return Vec::new();
    };

    let mut lines: Vec<String> = Vec::new();
    for s in sections {
        lines.push(format!("§f{SECTION_HEADING}"));
        lines.push(format!("§e{}", s.section));
        lines.push(format!("§f{SECTION_HEADING}"));
        lines.push(String::new());
        lines.push(String::new());

        for d in s.disciplines {
            // `StringUtils.isNotEmpty` : discipline vide ignorée.
            if !d.discipline.is_empty() {
                lines.push(format!("§e{}", d.discipline));
                lines.push(String::new());
                lines.push(String::new());
            }
            for t in d.titles {
                lines.push(format!("§7{}", t.title));
                for name in &t.names {
                    lines.push(format!("§f{NAME_PREFIX}{name}"));
                }
                lines.push(String::new());
                lines.push(String::new());
            }
        }
    }
    lines
}

/// Lignes d'un fichier poème (`end.txt` / `postcredits.txt`), à la `WinScreen` :
/// `PLAYERNAME` remplacé, token obfusqué → 3 à 6 « X » (LCG Java, graine 8124371),
/// retour à la ligne à 256 px, puis une ligne vide après chaque ligne source et
/// 8 lignes vides en fin de fichier.
pub fn load_poem(player_name: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    if let Ok(txt) = std::fs::read_to_string(END_PATH) {
        add_poem_file(&mut lines, &txt, player_name);
    }
    if let Ok(txt) = std::fs::read_to_string(POSTCREDITS_PATH) {
        add_poem_file(&mut lines, &txt, player_name);
    }
    lines
}

/// Contenu complet de `WinScreen` en mode poème : `end.txt`, crédits, `postcredits.txt`.
pub fn load_credits_poem(player_name: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    if let Ok(txt) = std::fs::read_to_string(END_PATH) {
        add_poem_file(&mut lines, &txt, player_name);
    }
    lines.extend(load_credits());
    if let Ok(txt) = std::fs::read_to_string(POSTCREDITS_PATH) {
        add_poem_file(&mut lines, &txt, player_name);
    }
    lines
}

fn add_poem_file(lines: &mut Vec<String>, text: &str, player_name: &str) {
    let mut rng = JavaRandom::new(8124371);
    for raw in text.lines() {
        let s = raw.replace("PLAYERNAME", player_name);
        let s = replace_obfuscated(&s, &mut rng);
        for wrapped in wrap_256(&s) {
            lines.push(wrapped);
        }
        lines.push(String::new());
    }
    for _ in 0..8 {
        lines.push(String::new());
    }
}

/// Remplace `OBFUSCATE_TOKEN` par 3 à 6 « X » (comme `"XXXXXXXX".substring(...)`).
fn replace_obfuscated(line: &str, rng: &mut JavaRandom) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find(OBFUSCATE_TOKEN) {
        out.push_str(&rest[..i]);
        let n = 3 + rng.next_int(4) as usize;
        for _ in 0..n {
            out.push('X');
        }
        rest = &rest[i + OBFUSCATE_TOKEN.len()..];
    }
    out.push_str(rest);
    out
}

/// Générateur `LegacyRandomSource` (LCG) pour la graine du token obfusqué.
struct JavaRandom {
    seed: i64,
}

const LCG_MULT: i64 = 25_214_903_917;
const LCG_ADD: i64 = 11;
const LCG_MASK: i64 = (1 << 48) - 1;

impl JavaRandom {
    fn new(seed: i64) -> Self {
        // LegacyRandomSource.setSeed : (seed ^ mult) & mask.
        Self {
            seed: (seed ^ LCG_MULT) & LCG_MASK,
        }
    }

    /// `LegacyRandomSource.next(bits)`.
    fn next_bits(&mut self, bits: u32) -> i64 {
        self.seed = (self.seed.wrapping_mul(LCG_MULT).wrapping_add(LCG_ADD)) & LCG_MASK;
        self.seed >> (48 - bits)
    }

    /// `nextInt` pour une borne puissance de deux (ici 4) : chemin rapide Vanilla.
    fn next_int(&mut self, bound: i64) -> i64 {
        (bound * self.next_bits(31)) >> 31
    }
}

// ───────────────────────────── Retour à la ligne ─────────────────────────────

/// Avance d'un glyphe en pixels (même table que `GuiRenderer`).
fn advance(c: char) -> f32 {
    if (c as u32) < 256 {
        crate::render::gui::char_width(c) as f32
    } else {
        5.0
    }
}

/// `Font.split(component, 256)` : découpe en mots à 256 px, en conservant les codes
/// legacy (invisibles) ; une ligne de continuation reprend le dernier code vu.
fn wrap_256(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_w = 0.0f32;
    let mut word = String::new();
    let mut word_w = 0.0f32;
    let mut carry: Option<char> = None;
    let mut chars = text.chars().peekable();

    while let Some(c) = chars.next() {
        if c == '§' {
            if let Some(&code) = chars.peek() {
                chars.next();
                carry = Some(code);
                // Le code reste dans le flux (zero largeur à l'affichage).
                if current.is_empty() && word.is_empty() {
                    current.push('§');
                    current.push(code);
                    current_w = 0.0;
                } else {
                    word.push('§');
                    word.push(code);
                }
                continue;
            }
        }
        if c == ' ' {
            commit_word(
                &mut out,
                &mut current,
                &mut current_w,
                &mut word,
                &mut word_w,
                carry,
            );
            if !current.is_empty() {
                current.push(' ');
                current_w += 4.0;
            }
        } else {
            word.push(c);
            word_w += advance(c);
        }
    }
    commit_word(
        &mut out,
        &mut current,
        &mut current_w,
        &mut word,
        &mut word_w,
        carry,
    );
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Ferme le mot courant ; renvoie à la ligne si `current + word` dépasse 256 px.
fn commit_word(
    out: &mut Vec<String>,
    current: &mut String,
    current_w: &mut f32,
    word: &mut String,
    word_w: &mut f32,
    carry: Option<char>,
) {
    if word.is_empty() {
        return;
    }
    if !current.is_empty() && *current_w + *word_w > 256.0 {
        // Retire l'espace de fin puis coupe.
        if current.ends_with(' ') {
            current.pop();
        }
        out.push(std::mem::take(current));
        if let Some(c) = carry {
            current.push('§');
            current.push(c);
        }
        *current_w = 0.0;
    }
    current.push_str(word);
    *current_w += *word_w;
    word.clear();
    *word_w = 0.0;
}

// ───────────────────────── Décodage des couleurs legacy ──────────────────────

fn is_format_code(c: char) -> bool {
    matches!(c, '0'..='9' | 'a'..='f' | 'k'..='o' | 'r' | 'A'..='F' | 'K'..='O' | 'R')
}

/// Code de couleur legacy → RGB (comme `ChatFormatting` / StringDecomposer).
pub fn color_of(code: Option<char>) -> [f32; 4] {
    let c = code.unwrap_or('f').to_ascii_lowercase();
    match c {
        '0' => [0.0, 0.0, 0.0, 1.0],
        '1' => [0.0, 0.0, 0.667, 1.0],
        '2' => [0.0, 0.667, 0.0, 1.0],
        '3' => [0.0, 0.667, 0.667, 1.0],
        '4' => [0.667, 0.0, 0.0, 1.0],
        '5' => [0.667, 0.0, 0.667, 1.0],
        '6' => [1.0, 0.667, 0.0, 1.0],
        '7' => [0.667, 0.667, 0.667, 1.0],
        '8' => [0.333, 0.333, 0.333, 1.0],
        '9' => [0.333, 0.333, 1.0, 1.0],
        'a' => [0.333, 1.0, 0.333, 1.0],
        'b' => [0.333, 1.0, 1.0, 1.0],
        'c' => [1.0, 0.333, 0.333, 1.0],
        'd' => [1.0, 0.333, 1.0, 1.0],
        'e' => [1.0, 1.0, 0.333, 1.0],
        _ => [1.0, 1.0, 1.0, 1.0],
    }
}

/// Première couleur de la ligne + texte sans codes legacy (une seule couleur par
/// ligne ici, contrairement aux dégradés intra-ligne de `StringDecomposer`).
pub fn decode_line(line: &str) -> (Option<char>, String) {
    let mut first: Option<char> = None;
    let mut text = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§' {
            if let Some(&code) = chars.peek() {
                if is_format_code(code) {
                    chars.next();
                    if first.is_none() {
                        first = Some(code);
                    }
                    continue;
                }
            }
        }
        text.push(c);
    }
    (first, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_line_strips_legacy_codes() {
        let (c, t) = decode_line("§eMojang Studios");
        assert_eq!(c, Some('e'));
        assert_eq!(t, "Mojang Studios");

        // Couleur = premier code ; les codes suivants sont retirés du texte.
        let (c, t) = decode_line("§3I see §fthe player you mean.");
        assert_eq!(c, Some('3'));
        assert_eq!(t, "I see the player you mean.");

        // Sans code : blanc par défaut, texte inchangé.
        let (c, t) = decode_line("Hello");
        assert_eq!(c, None);
        assert_eq!(t, "Hello");
    }
}
