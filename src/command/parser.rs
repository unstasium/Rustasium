// command/parser.rs — Tokenisation façon `com.mojang.brigadier.StringReader`
// (Brigadier 1.1.8, celui de Minecraft 1.20.1) :
//   - mots non quotés (`isAllowedInUnquotedString`) et chaînes entre guillemets
//     (échappements `\"`, `\\`, sinon `parsing.quote.escape`) ;
//   - nombres (int/double/float) avec les messages Vanilla exacts **et bornes**
//     (`read_int_bounded`/`read_double_bounded`/`read_float_bounded` :
//     `argument.integer.low`/`.big`, curseur ramené au début du nombre) ;
//   - booléens (`parsing.bool.invalid`) ;
//   - identifiants de ressource (`ResourceLocation.read` validé :
//     namespace `[a-z0-9_.-]+`, chemin `[a-z0-9/._-]+`) et ressources **ou
//     tags** (`ResourceOrTagArgument.parse` : `#minecraft:planks`) ;
//   - coordonnées relatives `~` et locales `^` (WorldCoordinate /
//     LocalCoordinates de 1.20.1) ;
//   - plages `..` (MinMaxBounds : `5`, `5..`, `..5`, `5..10`, `..`).
//
// Le curseur (`cursor`) sert de position fautive pour les erreurs
// (`<--[HERE]`) et de point de départ pour la suggestion partielle du Tab.
use super::dispatcher::CommandSyntaxException;

/// Résout une clé de traduction (repli en dur, identique à `en_us.json`).
fn tr(key: &str, fallback: &'static str) -> &'static str {
    let s = crate::minecraft_data::lang(key);
    if s.is_empty() {
        fallback
    } else {
        s
    }
}

/// Clés Vanilla utilisées par le lecteur (cf. `BrigadierExceptions`).
const K_EXPECTED_START_QUOTE: (&str, &str) = (
    "parsing.quote.expected.start",
    "Expected quote to start a string",
);
const K_EXPECTED_END_QUOTE: (&str, &str) = ("parsing.quote.expected.end", "Unclosed quoted string");
const K_INVALID_ESCAPE: (&str, &str) = (
    "parsing.quote.escape",
    "Invalid escape sequence '\\%s' in quoted string",
);
const K_INVALID_BOOL: (&str, &str) = (
    "parsing.bool.invalid",
    "Invalid boolean, expected 'true' or 'false' but found '%s'",
);
const K_INVALID_INT: (&str, &str) = ("parsing.int.invalid", "Invalid integer '%s'");
const K_EXPECTED_INT: (&str, &str) = ("parsing.int.expected", "Expected integer");
const K_INVALID_DOUBLE: (&str, &str) = ("parsing.double.invalid", "Invalid double '%s'");
const K_EXPECTED_DOUBLE: (&str, &str) = ("parsing.double.expected", "Expected double");
const K_INVALID_FLOAT: (&str, &str) = ("parsing.float.invalid", "Invalid float '%s'");
const K_EXPECTED_FLOAT: (&str, &str) = ("parsing.float.expected", "Expected float");
const K_INT_LOW: (&str, &str) = (
    "argument.integer.low",
    "Integer must not be less than %s, found %s",
);
const K_INT_BIG: (&str, &str) = (
    "argument.integer.big",
    "Integer must not be more than %s, found %s",
);
const K_DOUBLE_LOW: (&str, &str) = (
    "argument.double.low",
    "Double must not be less than %s, found %s",
);
const K_DOUBLE_BIG: (&str, &str) = (
    "argument.double.big",
    "Double must not be more than %s, found %s",
);
const K_FLOAT_LOW: (&str, &str) = (
    "argument.float.low",
    "Float must not be less than %s, found %s",
);
const K_FLOAT_BIG: (&str, &str) = (
    "argument.float.big",
    "Float must not be more than %s, found %s",
);
const K_INVALID_ID: (&str, &str) = ("argument.id.invalid", "Invalid ID");
const K_POS3D_INCOMPLETE: (&str, &str) = (
    "argument.pos3d.incomplete",
    "Incomplete (expected 3 coordinates)",
);
const K_POS2D_INCOMPLETE: (&str, &str) = (
    "argument.pos2d.incomplete",
    "Incomplete (expected 2 coordinates)",
);
const K_POS_MIXED: (&str, &str) = (
    "argument.pos.mixed",
    "Cannot mix world & local coordinates (everything must either use ^ or not)",
);
const K_POS_MISSING_DOUBLE: (&str, &str) = ("argument.pos.missing.double", "Expected a coordinate");
const K_POS_MISSING_INT: (&str, &str) = ("argument.pos.missing.int", "Expected a block position");
const K_RANGE_EMPTY: (&str, &str) = ("argument.range.empty", "Expected value or range of values");
const K_RANGE_SWAPPED: (&str, &str) = ("argument.range.swapped", "Min cannot be bigger than max");

/// Interpolation minimale des messages (`%s` séquentiel uniquement).
fn fill1(template: &str, value: &str) -> String {
    match template.find("%s") {
        Some(i) => format!("{}{}{}", &template[..i], value, &template[i + 2..]),
        None => template.to_string(),
    }
}

/// Interpolation de deux `%s` séquentiels (messages `Dynamic2CommandExceptionType`).
fn fill2(template: &str, first: &str, second: &str) -> String {
    fill1(&fill1(template, first), second)
}

/// Nombre au format Java (`String.valueOf(double)` : `1.0`, `0.5`) utilisé par
/// les messages de bornes des types flottants.
fn decimal(v: f64) -> String {
    if v.is_finite() && v == v.trunc() {
        format!("{:.1}", v)
    } else {
        format!("{}", v)
    }
}

/// Lecteur de commande façon Brigadier : chaîne + curseur (en octets).
#[derive(Clone, Debug)]
pub struct StringReader {
    input: String,
    cursor: usize,
}

impl StringReader {
    pub fn new(input: impl Into<String>) -> Self {
        Self {
            input: input.into(),
            cursor: 0,
        }
    }

    pub fn input(&self) -> &str {
        &self.input
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        self.cursor = cursor.min(self.input.len());
    }

    pub fn can_read(&self) -> bool {
        self.cursor < self.input.len()
    }

    /// `canRead(length)` de Brigadier : au moins `n` caractères restants.
    pub fn can_read_at(&self, n: usize) -> bool {
        self.cursor + n <= self.input.len()
    }

    pub fn remaining(&self) -> &str {
        &self.input[self.cursor..]
    }

    pub fn peek(&self) -> Option<char> {
        self.remaining().chars().next()
    }

    pub fn peek_at(&self, n: usize) -> Option<char> {
        self.remaining().chars().nth(n)
    }

    pub fn read(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.cursor += c.len_utf8();
        Some(c)
    }

    pub fn skip(&mut self) {
        if let Some(c) = self.peek() {
            self.cursor += c.len_utf8();
        }
    }

    /// Saute une suite d'espaces (le séparateur d'arguments Vanilla).
    pub fn skip_whitespace(&mut self) {
        while self.peek() == Some(' ') {
            self.skip();
        }
    }

    /// Erreur pointant sur le curseur courant.
    pub fn error(&self, message: impl Into<String>) -> CommandSyntaxException {
        CommandSyntaxException::at(message, &self.input, self.cursor)
    }

    // ── Mots / chaînes ────────────────────────────────────────────────────────

    /// `isAllowedInUnquotedString` (Brigadier).
    fn is_allowed_in_unquoted(c: char) -> bool {
        c.is_ascii_digit()
            || c.is_ascii_alphabetic()
            || c == '_'
            || c == '-'
            || c == '.'
            || c == '+'
    }

    /// `readUnquotedString` : ne peut pas échouer (peut retourner "").
    pub fn read_unquoted_string(&mut self) -> String {
        let start = self.cursor;
        while let Some(c) = self.peek() {
            if Self::is_allowed_in_unquoted(c) {
                self.skip();
            } else {
                break;
            }
        }
        self.input[start..self.cursor].to_string()
    }

    /// Lit jusqu'à l'espace suivant (matching des littéraux, `LiteralCommandNode`).
    pub fn read_until_space(&mut self) -> String {
        let start = self.cursor;
        while self.peek().is_some() && self.peek() != Some(' ') {
            self.skip();
        }
        self.input[start..self.cursor].to_string()
    }

    /// `readString` : chaîne quotée (`"` ou `'`) ou mot non quoté.
    pub fn read_string(&mut self) -> Result<String, CommandSyntaxException> {
        if !self.can_read() {
            return Ok(String::new());
        }
        match self.peek() {
            Some('"') | Some('\'') => self.read_quoted_string(),
            _ => Ok(self.read_unquoted_string()),
        }
    }

    /// `readQuotedString` : échappements `\"`, `\'`, `\\` uniquement.
    pub fn read_quoted_string(&mut self) -> Result<String, CommandSyntaxException> {
        if !self.can_read() {
            return Ok(String::new());
        }
        let quote = match self.peek() {
            Some(c @ ('"' | '\'')) => c,
            _ => return Err(self.error(tr(K_EXPECTED_START_QUOTE.0, K_EXPECTED_START_QUOTE.1))),
        };
        self.skip();
        let mut out = String::new();
        let mut escaped = false;
        while let Some(c) = self.read() {
            if escaped {
                if c == quote || c == '\\' {
                    out.push(c);
                    escaped = false;
                } else {
                    return Err(self.error(fill1(
                        tr(K_INVALID_ESCAPE.0, K_INVALID_ESCAPE.1),
                        &c.to_string(),
                    )));
                }
            } else if c == '\\' {
                escaped = true;
            } else if c == quote {
                return Ok(out);
            } else {
                out.push(c);
            }
        }
        Err(self.error(tr(K_EXPECTED_END_QUOTE.0, K_EXPECTED_END_QUOTE.1)))
    }

    // ── Nombres ───────────────────────────────────────────────────────────────

    /// `readNumber` : consomme [0-9.-] ; true si au moins un caractère.
    fn read_number(&mut self) -> bool {
        let start = self.cursor;
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == '.' || c == '-' {
                self.skip();
            } else {
                break;
            }
        }
        self.cursor > start
    }

    fn read_parsed<T: std::str::FromStr>(
        &mut self,
        expected: (&str, &'static str),
        invalid: (&str, &'static str),
    ) -> Result<T, CommandSyntaxException> {
        let start = self.cursor;
        if self.read_number() {
            let number = self.input[start..self.cursor].to_string();
            match number.parse::<T>() {
                Ok(v) => return Ok(v),
                Err(_) => {
                    self.cursor = start;
                    return Err(self.error(fill1(tr(invalid.0, invalid.1), &number)));
                }
            }
        }
        self.cursor = start;
        Err(self.error(tr(expected.0, expected.1)))
    }

    pub fn read_int(&mut self) -> Result<i32, CommandSyntaxException> {
        self.read_parsed(K_EXPECTED_INT, K_INVALID_INT)
    }

    /// `IntegerArgumentType.parse` : lit un entier puis applique les bornes
    /// (`argument.integer.low`/`.big`, curseur ramené au début du nombre).
    pub fn read_int_bounded(
        &mut self,
        min: Option<i32>,
        max: Option<i32>,
    ) -> Result<i32, CommandSyntaxException> {
        let start = self.cursor;
        let value = self.read_int()?;
        if let Some(min) = min {
            if value < min {
                self.cursor = start;
                return Err(self.error(fill2(
                    tr(K_INT_LOW.0, K_INT_LOW.1),
                    &min.to_string(),
                    &value.to_string(),
                )));
            }
        }
        if let Some(max) = max {
            if value > max {
                self.cursor = start;
                return Err(self.error(fill2(
                    tr(K_INT_BIG.0, K_INT_BIG.1),
                    &max.to_string(),
                    &value.to_string(),
                )));
            }
        }
        Ok(value)
    }

    pub fn read_double(&mut self) -> Result<f64, CommandSyntaxException> {
        self.read_parsed(K_EXPECTED_DOUBLE, K_INVALID_DOUBLE)
    }

    /// `DoubleArgumentType.parse` : bornes `argument.double.low`/`.big`.
    pub fn read_double_bounded(
        &mut self,
        min: Option<f64>,
        max: Option<f64>,
    ) -> Result<f64, CommandSyntaxException> {
        let start = self.cursor;
        let value = self.read_double()?;
        if let Some(min) = min {
            if value < min {
                self.cursor = start;
                return Err(self.error(fill2(
                    tr(K_DOUBLE_LOW.0, K_DOUBLE_LOW.1),
                    &decimal(min),
                    &decimal(value),
                )));
            }
        }
        if let Some(max) = max {
            if value > max {
                self.cursor = start;
                return Err(self.error(fill2(
                    tr(K_DOUBLE_BIG.0, K_DOUBLE_BIG.1),
                    &decimal(max),
                    &decimal(value),
                )));
            }
        }
        Ok(value)
    }

    pub fn read_float(&mut self) -> Result<f32, CommandSyntaxException> {
        self.read_parsed(K_EXPECTED_FLOAT, K_INVALID_FLOAT)
    }

    /// `FloatArgumentType.parse` : bornes `argument.float.low`/`.big`.
    pub fn read_float_bounded(
        &mut self,
        min: Option<f32>,
        max: Option<f32>,
    ) -> Result<f32, CommandSyntaxException> {
        let start = self.cursor;
        let value = self.read_float()?;
        if let Some(min) = min {
            if value < min {
                self.cursor = start;
                return Err(self.error(fill2(
                    tr(K_FLOAT_LOW.0, K_FLOAT_LOW.1),
                    &decimal(min as f64),
                    &decimal(value as f64),
                )));
            }
        }
        if let Some(max) = max {
            if value > max {
                self.cursor = start;
                return Err(self.error(fill2(
                    tr(K_FLOAT_BIG.0, K_FLOAT_BIG.1),
                    &decimal(max as f64),
                    &decimal(value as f64),
                )));
            }
        }
        Ok(value)
    }

    /// `readBoolean` : `true`/`false` (chaîne quotée acceptée).
    pub fn read_bool(&mut self) -> Result<bool, CommandSyntaxException> {
        let start = self.cursor;
        let value = self.read_string()?;
        if value == "true" {
            return Ok(true);
        }
        if value == "false" {
            return Ok(false);
        }
        self.cursor = start;
        Err(self.error(fill1(tr(K_INVALID_BOOL.0, K_INVALID_BOOL.1), &value)))
    }

    /// `isAllowedInResourceLocation` (ResourceLocation.read) : [0-9a-z_:/. -].
    pub fn read_resource_location(&mut self) -> String {
        let start = self.cursor;
        while let Some(c) = self.peek() {
            if Self::is_allowed_in_resource_location(c) {
                self.skip();
            } else {
                break;
            }
        }
        self.input[start..self.cursor].to_string()
    }

    /// `ResourceLocation.isAllowedInResourceLocation`.
    pub fn is_allowed_in_resource_location(c: char) -> bool {
        c.is_ascii_digit()
            || c.is_ascii_lowercase()
            || c == '_'
            || c == ':'
            || c == '/'
            || c == '.'
            || c == '-'
    }

    /// `ResourceLocation.read` : scanne les caractères autorisés puis valide le
    /// namespace (`[a-z0-9_.-]+`, défaut `minecraft`) et le chemin
    /// (`[a-z0-9/._-]+`, non vide). Le curseur recule sur une syntaxe invalide
    /// et l'erreur Vanilla `Invalid ID` (`argument.id.invalid`) pointe dessus.
    pub fn read_resource_location_checked(
        &mut self,
    ) -> Result<ResourceLocation, CommandSyntaxException> {
        let start = self.cursor;
        let raw = self.read_resource_location();
        match ResourceLocation::parse(&raw) {
            Some(location) => Ok(location),
            None => {
                self.cursor = start;
                Err(self.error(tr(K_INVALID_ID.0, K_INVALID_ID.1)))
            }
        }
    }

    /// `ResourceOrTagArgument.parse` : ressource (`foo`, `ns:foo`) ou tag
    /// (`#ns:foo`), le `#` étant consommé avant la ressource.
    pub fn read_resource_or_tag(&mut self) -> Result<ResourceOrTag, CommandSyntaxException> {
        if self.can_read() && self.peek() == Some('#') {
            self.skip();
            Ok(ResourceOrTag::Tag(self.read_resource_location_checked()?))
        } else {
            Ok(ResourceOrTag::Resource(
                self.read_resource_location_checked()?,
            ))
        }
    }

    // ── Coordonnées (`WorldCoordinate` / `LocalCoordinates`) ─────────────────

    /// Une composante de coordonnée : absolue, relative `~` ou locale `^`.
    fn read_world_coord_double(
        &mut self,
        center_integers: bool,
    ) -> Result<Coord, CommandSyntaxException> {
        if !self.can_read() {
            return Err(self.error(tr(K_POS_MISSING_DOUBLE.0, K_POS_MISSING_DOUBLE.1)));
        }
        if self.peek() == Some('^') {
            return Err(self.error(tr(K_POS_MIXED.0, K_POS_MIXED.1)));
        }
        let relative = self.peek() == Some('~');
        if relative {
            self.skip();
        }
        let number_start = self.cursor;
        let value = if self.can_read() && self.peek() != Some(' ') {
            self.read_double()?
        } else {
            0.0
        };
        let text = self.input[number_start..self.cursor].to_string();
        if relative && text.is_empty() {
            return Ok(Coord::Relative(0.0));
        }
        // `centerCorrect` (Vec3Argument.vec3()) : un entier absolu est centré.
        let value = if !text.contains('.') && !relative && center_integers {
            value + 0.5
        } else {
            value
        };
        Ok(if relative {
            Coord::Relative(value)
        } else {
            Coord::Absolute(value)
        })
    }

    fn read_world_coord_int(&mut self) -> Result<Coord, CommandSyntaxException> {
        if !self.can_read() {
            return Err(self.error(tr(K_POS_MISSING_INT.0, K_POS_MISSING_INT.1)));
        }
        if self.peek() == Some('^') {
            return Err(self.error(tr(K_POS_MIXED.0, K_POS_MIXED.1)));
        }
        let relative = self.peek() == Some('~');
        if relative {
            self.skip();
        }
        let value = if self.can_read() && self.peek() != Some(' ') {
            if relative {
                self.read_double()?
            } else {
                self.read_int()? as f64
            }
        } else {
            0.0
        };
        Ok(if relative {
            Coord::Relative(value)
        } else {
            Coord::Absolute(value)
        })
    }

    fn read_local_double(&mut self, start: usize) -> Result<Coord, CommandSyntaxException> {
        if !self.can_read() {
            return Err(self.error(tr(K_POS_MISSING_DOUBLE.0, K_POS_MISSING_DOUBLE.1)));
        }
        if self.peek() != Some('^') {
            self.cursor = start;
            return Err(self.error(tr(K_POS_MIXED.0, K_POS_MIXED.1)));
        }
        self.skip();
        let value = if self.can_read() && self.peek() != Some(' ') {
            self.read_double()?
        } else {
            0.0
        };
        Ok(Coord::Local(value))
    }

    fn read_local_coordinates(&mut self) -> Result<Coordinates, CommandSyntaxException> {
        let start = self.cursor;
        let x = self.read_local_double(start)?;
        if self.can_read() && self.peek() == Some(' ') {
            self.skip();
            let y = self.read_local_double(start)?;
            if self.can_read() && self.peek() == Some(' ') {
                self.skip();
                let z = self.read_local_double(start)?;
                return Ok(Coordinates { x, y, z });
            }
        }
        self.cursor = start;
        Err(self.error(tr(K_POS3D_INCOMPLETE.0, K_POS3D_INCOMPLETE.1)))
    }

    /// `WorldCoordinates.parseDouble` (3 composantes, `~` autorisé).
    pub fn read_world_coordinates_double(
        &mut self,
        center_integers: bool,
    ) -> Result<Coordinates, CommandSyntaxException> {
        let start = self.cursor;
        let x = self.read_world_coord_double(center_integers)?;
        if self.can_read() && self.peek() == Some(' ') {
            self.skip();
            let y = self.read_world_coord_double(false)?;
            if self.can_read() && self.peek() == Some(' ') {
                self.skip();
                let z = self.read_world_coord_double(center_integers)?;
                return Ok(Coordinates { x, y, z });
            }
        }
        self.cursor = start;
        Err(self.error(tr(K_POS3D_INCOMPLETE.0, K_POS3D_INCOMPLETE.1)))
    }

    /// `WorldCoordinates.parseInt` (positions de bloc : entiers absolus).
    pub fn read_world_coordinates_int(&mut self) -> Result<Coordinates, CommandSyntaxException> {
        let start = self.cursor;
        let x = self.read_world_coord_int()?;
        if self.can_read() && self.peek() == Some(' ') {
            self.skip();
            let y = self.read_world_coord_int()?;
            if self.can_read() && self.peek() == Some(' ') {
                self.skip();
                let z = self.read_world_coord_int()?;
                return Ok(Coordinates { x, y, z });
            }
        }
        self.cursor = start;
        Err(self.error(tr(K_POS3D_INCOMPLETE.0, K_POS3D_INCOMPLETE.1)))
    }

    /// `Vec3Argument.parse` : local `^` si la première composante commence par
    /// `^`, sinon coordonnées monde (doubles, entiers centrés).
    pub fn read_vec3(&mut self) -> Result<Coordinates, CommandSyntaxException> {
        if self.can_read() && self.peek() == Some('^') {
            self.read_local_coordinates()
        } else {
            self.read_world_coordinates_double(true)
        }
    }

    /// `Vec2Argument.vec2()` : `x z` (deux composantes, entiers centrés via
    /// `centerCorrect = true`, `~` relatif). `y` vaut 0 comme `WorldCoordinates`
    /// de Vanilla.
    pub fn read_vec2(&mut self) -> Result<Coordinates, CommandSyntaxException> {
        let start = self.cursor;
        let x = self.read_world_coord_double(true)?;
        if self.can_read() && self.peek() == Some(' ') {
            self.skip();
            let z = self.read_world_coord_double(true)?;
            return Ok(Coordinates {
                x,
                y: Coord::Absolute(0.0),
                z,
            });
        }
        self.cursor = start;
        Err(self.error(tr(K_POS2D_INCOMPLETE.0, K_POS2D_INCOMPLETE.1)))
    }

    /// `Vec2Argument.vec2(false)` : `yaw pitch`, `~` relatif, sans centrage.
    pub fn read_rotation(
        &mut self,
    ) -> Result<(Coord, Coord), CommandSyntaxException> {
        let start = self.cursor;
        let yaw = self.read_world_coord_double(false)?;
        if self.can_read() && self.peek() == Some(' ') {
            self.skip();
            let pitch = self.read_world_coord_double(false)?;
            return Ok((yaw, pitch));
        }
        self.cursor = start;
        Err(self.error(tr(K_POS_MISSING_DOUBLE.0, K_POS_MISSING_DOUBLE.1)))
    }

    /// `BlockPosArgument.parse` : local `^` sinon coordonnées monde entières.
    pub fn read_block_pos(&mut self) -> Result<Coordinates, CommandSyntaxException> {
        if self.can_read() && self.peek() == Some('^') {
            self.read_local_coordinates()
        } else {
            self.read_world_coordinates_int()
        }
    }

    // ── Plages `..` (MinMaxBounds) ────────────────────────────────────────────

    /// Lit un nombre de plage (s'arrête devant `..`).
    fn read_range_number(&mut self, ints: bool) -> Result<Option<f64>, CommandSyntaxException> {
        let start = self.cursor;
        while let Some(c) = self.peek() {
            let allowed = c.is_ascii_digit()
                || c == '-'
                || (c == '.' && !(self.can_read_at(2) && self.peek_at(1) == Some('.')));
            if allowed {
                self.skip();
            } else {
                break;
            }
        }
        let text = self.input[start..self.cursor].to_string();
        if text.is_empty() {
            return Ok(None);
        }
        if ints {
            match text.parse::<i32>() {
                Ok(v) => Ok(Some(v as f64)),
                Err(_) => Err(self.error(fill1(tr(K_INVALID_INT.0, K_INVALID_INT.1), &text))),
            }
        } else {
            match text.parse::<f64>() {
                Ok(v) => Ok(Some(v)),
                Err(_) => Err(self.error(fill1(tr(K_INVALID_DOUBLE.0, K_INVALID_DOUBLE.1), &text))),
            }
        }
    }

    fn read_range(
        &mut self,
        ints: bool,
    ) -> Result<(Option<f64>, Option<f64>), CommandSyntaxException> {
        if !self.can_read() {
            return Err(self.error(tr(K_RANGE_EMPTY.0, K_RANGE_EMPTY.1)));
        }
        let start = self.cursor;
        let result = (|| {
            let min = self.read_range_number(ints)?;
            let max;
            if self.can_read_at(2) && self.peek() == Some('.') && self.peek_at(1) == Some('.') {
                self.skip();
                self.skip();
                max = self.read_range_number(ints)?;
                if min.is_none() && max.is_none() {
                    return Err(self.error(tr(K_RANGE_EMPTY.0, K_RANGE_EMPTY.1)));
                }
            } else {
                max = min;
            }
            if let (Some(a), Some(b)) = (min, max) {
                if a > b {
                    return Err(self.error(tr(K_RANGE_SWAPPED.0, K_RANGE_SWAPPED.1)));
                }
            }
            Ok((min, max))
        })();
        if result.is_err() {
            self.cursor = start;
        }
        result
    }

    /// Plage d'entiers : `5`, `5..`, `..5`, `5..10`, `..`.
    pub fn read_int_range(&mut self) -> Result<IntRange, CommandSyntaxException> {
        let (min, max) = self.read_range(true)?;
        Ok(IntRange {
            min: min.map(|v| v as i32),
            max: max.map(|v| v as i32),
        })
    }

    /// Plage de doubles.
    pub fn read_double_range(&mut self) -> Result<DoubleRange, CommandSyntaxException> {
        let (min, max) = self.read_range(false)?;
        Ok(DoubleRange { min, max })
    }
}

/// Identifiant de ressource validé (`ResourceLocation`) : namespace + chemin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceLocation {
    pub namespace: String,
    pub path: String,
}

impl ResourceLocation {
    /// `ResourceLocation.tryParse` : namespace `[a-z0-9_.-]+` (défaut
    /// `minecraft`), chemin `[a-z0-9/._-]+` non vide, un seul `:` ;
    /// `None` si la syntaxe est invalide.
    pub fn parse(raw: &str) -> Option<Self> {
        let (namespace, path) = match raw.split_once(':') {
            Some((ns, path)) => {
                if path.contains(':') {
                    return None;
                }
                (if ns.is_empty() { "minecraft" } else { ns }, path)
            }
            None => ("minecraft", raw),
        };
        if !valid_namespace(namespace) || !valid_path(path) {
            return None;
        }
        Some(Self {
            namespace: namespace.to_string(),
            path: path.to_string(),
        })
    }

    /// Namespace du registre Vanilla par défaut.
    pub const DEFAULT_NAMESPACE: &'static str = "minecraft";
}

impl std::fmt::Display for ResourceLocation {
    /// Forme canonique (`namespace:path`), comme `ResourceLocation.toString`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.namespace, self.path)
    }
}

/// `ResourceLocation.validNamespaceChar` restreint : `[a-z0-9_.-]+`.
fn valid_namespace(namespace: &str) -> bool {
    !namespace.is_empty()
        && namespace.chars().all(|c| {
            c.is_ascii_digit() || c.is_ascii_lowercase() || c == '_' || c == '-' || c == '.'
        })
}

/// `ResourceLocation.validPathChar` restreint : `[a-z0-9/._-]+` (non vide).
fn valid_path(path: &str) -> bool {
    !path.is_empty()
        && path.chars().all(|c| {
            c.is_ascii_digit()
                || c.is_ascii_lowercase()
                || c == '_'
                || c == '-'
                || c == '.'
                || c == '/'
        })
}

/// `ResourceOrTagArgument.Result` : une ressource ou un tag d'un registre.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceOrTag {
    Resource(ResourceLocation),
    Tag(ResourceLocation),
}

impl ResourceOrTag {
    /// Identifiant porté par le résultat (ressource ou tag).
    pub fn location(&self) -> &ResourceLocation {
        match self {
            ResourceOrTag::Resource(location) | ResourceOrTag::Tag(location) => location,
        }
    }

    pub fn is_tag(&self) -> bool {
        matches!(self, ResourceOrTag::Tag(_))
    }
}

/// Une composante de coordonnée.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Coord {
    /// Valeur absolue (`8.5`).
    Absolute(f64),
    /// Valeur relative à la source (`~`, `~5`, `~-2`).
    Relative(f64),
    /// Valeur locale (repère caméra) : `^` (gauche), `^` (haut), `^` (avant).
    Local(f64),
}

impl Coord {
    pub fn value(self) -> f64 {
        match self {
            Coord::Absolute(v) | Coord::Relative(v) | Coord::Local(v) => v,
        }
    }

    pub fn is_relative(self) -> bool {
        matches!(self, Coord::Relative(_))
    }

    pub fn is_local(self) -> bool {
        matches!(self, Coord::Local(_))
    }
}

/// Triple de coordonnées (absolues / relatives / locales) non résolues.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coordinates {
    pub x: Coord,
    pub y: Coord,
    pub z: Coord,
}

impl Coordinates {
    pub fn is_local(&self) -> bool {
        self.x.is_local() || self.y.is_local() || self.z.is_local()
    }

    pub fn is_relative(&self) -> bool {
        self.x.is_relative() || self.y.is_relative() || self.z.is_relative()
    }

    /// Résolution monde (doubles) — `Coordinates.getPosition` + `LocalCoordinates.getPosition`.
    ///
    /// Les coordonnées locales utilisent le repère caméra du joueur
    /// (`left`, `up`, `forwards`) : simplification documentée, la source
    /// Vanilla exacte (yaw/pitch Java + anchor des yeux) n'est pas reproduite.
    pub fn resolve(&self, origin: [f64; 3], yaw_deg: f32, pitch_deg: f32) -> [f64; 3] {
        if self.is_local() {
            let yaw = yaw_deg.to_radians();
            let pitch = pitch_deg.to_radians();
            // `forward_vector` du moteur : (cos yaw cos pitch, -sin pitch, sin yaw cos pitch).
            let f = [
                (yaw.cos() * pitch.cos()) as f64,
                (-pitch.sin()) as f64,
                (yaw.sin() * pitch.cos()) as f64,
            ];
            // right = forward × up (Y) ; left = -right ; up_local = right × forward.
            // Repère Vanilla `LocalCoordinates` : (left, up, forwards).
            let r = [-f[2], 0.0, f[0]];
            let r_len = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
            let right = if r_len > 1e-9 {
                [r[0] / r_len, r[1] / r_len, r[2] / r_len]
            } else {
                [0.0, 0.0, 1.0]
            };
            let up = [
                right[1] * f[2] - right[2] * f[1],
                right[2] * f[0] - right[0] * f[2],
                right[0] * f[1] - right[1] * f[0],
            ];
            let left = [-right[0], -right[1], -right[2]];
            let mut out = origin;
            for (v, basis) in [
                (self.x.value(), left),
                (self.y.value(), up),
                (self.z.value(), f),
            ] {
                out[0] += v * basis[0];
                out[1] += v * basis[1];
                out[2] += v * basis[2];
            }
            out
        } else {
            [
                self.x.value() + if self.x.is_relative() { origin[0] } else { 0.0 },
                self.y.value() + if self.y.is_relative() { origin[1] } else { 0.0 },
                self.z.value() + if self.z.is_relative() { origin[2] } else { 0.0 },
            ]
        }
    }

    /// Résolution en position de bloc : `BlockPos.containing` (floor).
    pub fn resolve_block(&self, origin: [f64; 3], yaw_deg: f32, pitch_deg: f32) -> [i32; 3] {
        let p = self.resolve(origin, yaw_deg, pitch_deg);
        [
            p[0].floor() as i32,
            p[1].floor() as i32,
            p[2].floor() as i32,
        ]
    }
}

/// Plage d'entiers (`MinMaxBounds.Ints`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntRange {
    pub min: Option<i32>,
    pub max: Option<i32>,
}

/// Plage de doubles (`MinMaxBounds.Doubles`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DoubleRange {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaines_quotees_et_echappements() {
        let mut r = StringReader::new(r#""a b" "c\"d" "e\\f" 'g h'"#);
        assert_eq!(r.read_string().unwrap(), "a b");
        r.skip_whitespace();
        assert_eq!(r.read_string().unwrap(), "c\"d");
        r.skip_whitespace();
        assert_eq!(r.read_string().unwrap(), "e\\f");
        r.skip_whitespace();
        assert_eq!(r.read_string().unwrap(), "g h");
        assert!(!r.can_read());
    }

    #[test]
    fn chaine_quotees_erreurs_vanilla() {
        let mut r = StringReader::new("\"abc");
        let e = r.read_string().unwrap_err();
        assert_eq!(e.message, "Unclosed quoted string");
        assert_eq!(e.cursor, Some(4));

        let mut r = StringReader::new("\"a\\qb\"");
        let e = r.read_string().unwrap_err();
        assert_eq!(e.message, "Invalid escape sequence '\\q' in quoted string");
    }

    #[test]
    fn nombres_et_booléens() {
        let mut r = StringReader::new("42 -7 1.5 true false");
        assert_eq!(r.read_int().unwrap(), 42);
        r.skip_whitespace();
        assert_eq!(r.read_int().unwrap(), -7);
        r.skip_whitespace();
        assert_eq!(r.read_double().unwrap(), 1.5);
        r.skip_whitespace();
        assert!(r.read_bool().unwrap());
        r.skip_whitespace();
        assert!(!r.read_bool().unwrap());

        let mut r = StringReader::new("xyz");
        assert_eq!(r.read_int().unwrap_err().message, "Expected integer");
        let mut r = StringReader::new("1.2.3");
        assert_eq!(r.read_int().unwrap_err().message, "Invalid integer '1.2.3'");
        let mut r = StringReader::new("nope");
        assert_eq!(
            r.read_bool().unwrap_err().message,
            "Invalid boolean, expected 'true' or 'false' but found 'nope'"
        );
    }

    #[test]
    fn coordonnees_relatives() {
        let mut r = StringReader::new("~ ~5 ~-2");
        let c = r.read_vec3().unwrap();
        assert_eq!(c.x, Coord::Relative(0.0));
        assert_eq!(c.y, Coord::Relative(5.0));
        assert_eq!(c.z, Coord::Relative(-2.0));
        // Origine (8.5, 100.0, 8.5) → (8.5, 105.0, 6.5).
        assert_eq!(c.resolve([8.5, 100.0, 8.5], 0.0, 0.0), [8.5, 105.0, 6.5]);
    }

    #[test]
    fn coordonnees_absolues_entieres_centrees() {
        // Vec3Argument.vec3() : `8 100 8` → 8.5 / 100.0 / 8.5
        // (Vanilla ne centre que X et Z — le Y reste la position des pieds).
        let mut r = StringReader::new("8 100 8");
        let c = r.read_vec3().unwrap();
        assert_eq!(c.x, Coord::Absolute(8.5));
        assert_eq!(c.y, Coord::Absolute(100.0));
        assert_eq!(c.z, Coord::Absolute(8.5));
        // BlockPosArgument : entiers absolus non centrés.
        let mut r = StringReader::new("8 100 8");
        let c = r.read_block_pos().unwrap();
        assert_eq!(c.resolve_block([0.0, 0.0, 0.0], 0.0, 0.0), [8, 100, 8]);
        // Décimal refusé pour une position de bloc.
        let mut r = StringReader::new("8.5 100 8");
        assert_eq!(
            r.read_block_pos().unwrap_err().message,
            "Invalid integer '8.5'"
        );
    }

    #[test]
    fn coordonnees_locales_et_mixte() {
        let mut r = StringReader::new("^ ^1 ^-5");
        let c = r.read_vec3().unwrap();
        assert!(c.is_local());
        assert_eq!(c.x, Coord::Local(0.0));
        assert_eq!(c.y, Coord::Local(1.0));
        assert_eq!(c.z, Coord::Local(-5.0));

        // `^1` = gauche : yaw 0 (est, +X) → nord (−Z) ; `^ ^ ^10` = avant (+X).
        let mut r = StringReader::new("^1 ^ ^10");
        let c = r.read_vec3().unwrap();
        let p = c.resolve([0.0, 0.0, 0.0], 0.0, 0.0);
        assert!((p[0] - 10.0).abs() < 1e-4, "{p:?}");
        assert!(p[1].abs() < 1e-4, "{p:?}");
        assert!((p[2] + 1.0).abs() < 1e-4, "{p:?}");

        // Mélange `^`/monde → message Vanilla.
        let mut r = StringReader::new("^ 1 2");
        let e = r.read_vec3().unwrap_err();
        assert_eq!(
            e.message,
            "Cannot mix world & local coordinates (everything must either use ^ or not)"
        );

        // Incomplet : 2 coordonnées sur 3.
        let mut r = StringReader::new("1 2");
        let e = r.read_vec3().unwrap_err();
        assert_eq!(e.message, "Incomplete (expected 3 coordinates)");
        assert_eq!(e.cursor, Some(0));
    }

    #[test]
    fn plages() {
        let mut r = StringReader::new("5");
        assert_eq!(
            r.read_int_range().unwrap(),
            IntRange {
                min: Some(5),
                max: Some(5)
            }
        );
        let mut r = StringReader::new("5..");
        assert_eq!(
            r.read_int_range().unwrap(),
            IntRange {
                min: Some(5),
                max: None
            }
        );
        let mut r = StringReader::new("..5");
        assert_eq!(
            r.read_int_range().unwrap(),
            IntRange {
                min: None,
                max: Some(5)
            }
        );
        let mut r = StringReader::new("5..10");
        assert_eq!(
            r.read_int_range().unwrap(),
            IntRange {
                min: Some(5),
                max: Some(10)
            }
        );
        // `..` seul est refusé par MinMaxBounds (ERROR_EMPTY), comme Vanilla.
        let mut r = StringReader::new("..");
        assert_eq!(
            r.read_int_range().unwrap_err().message,
            "Expected value or range of values"
        );

        let mut r = StringReader::new("10..5");
        assert_eq!(
            r.read_int_range().unwrap_err().message,
            "Min cannot be bigger than max"
        );
        let mut r = StringReader::new("1.5..2");
        assert_eq!(
            r.read_int_range().unwrap_err().message,
            "Invalid integer '1.5'"
        );

        let mut r = StringReader::new("0.5..1.5");
        assert_eq!(
            r.read_double_range().unwrap(),
            DoubleRange {
                min: Some(0.5),
                max: Some(1.5)
            }
        );
    }

    #[test]
    fn position_de_bloc_relative() {
        // `~ ~10 ~` sur une origine (8.5, 100.0, 8.5) → bloc (8, 110, 8).
        let mut r = StringReader::new("~ ~10 ~");
        let c = r.read_block_pos().unwrap();
        assert_eq!(c.resolve_block([8.5, 100.0, 8.5], 0.0, 0.0), [8, 110, 8]);
    }

    #[test]
    fn nombres_avec_bornes_vanilla() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");

        // `IntegerArgumentType.parse` : message + curseur ramené au début du nombre.
        let mut r = StringReader::new("0");
        let e = r.read_int_bounded(Some(1), None).unwrap_err();
        assert_eq!(e.message, "Integer must not be less than 1, found 0");
        assert_eq!(e.cursor, Some(0));
        assert_eq!(r.cursor(), 0, "curseur ramené au début du nombre");

        let mut r = StringReader::new("65");
        let e = r.read_int_bounded(None, Some(64)).unwrap_err();
        assert_eq!(e.message, "Integer must not be more than 64, found 65");

        // Bornes respectées.
        let mut r = StringReader::new("64");
        assert_eq!(r.read_int_bounded(Some(1), Some(64)).unwrap(), 64);

        // Doubles / flottants : format Java des bornes (`1.0`, `0.5`).
        let mut r = StringReader::new("0.5");
        let e = r.read_double_bounded(Some(1.0), None).unwrap_err();
        assert_eq!(e.message, "Double must not be less than 1.0, found 0.5");

        let mut r = StringReader::new("2.5");
        let e = r.read_double_bounded(None, Some(1.0)).unwrap_err();
        assert_eq!(e.message, "Double must not be more than 1.0, found 2.5");

        let mut r = StringReader::new("0.25");
        let e = r.read_float_bounded(Some(0.5), None).unwrap_err();
        assert_eq!(e.message, "Float must not be less than 0.5, found 0.25");

        let mut r = StringReader::new("3.5");
        let e = r.read_float_bounded(None, Some(2.0)).unwrap_err();
        assert_eq!(e.message, "Float must not be more than 2.0, found 3.5");
    }

    #[test]
    fn resource_locations_valides_et_invalides() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");

        // `ResourceLocation.tryParse` : namespace implicite `minecraft`.
        assert_eq!(
            ResourceLocation::parse("stone"),
            Some(ResourceLocation {
                namespace: "minecraft".into(),
                path: "stone".into()
            })
        );
        assert_eq!(
            ResourceLocation::parse("other:stone"),
            Some(ResourceLocation {
                namespace: "other".into(),
                path: "stone".into()
            })
        );
        assert_eq!(
            ResourceLocation::parse("stone").unwrap().to_string(),
            "minecraft:stone"
        );
        // Syntaxes refusées : chemin vide, majuscules, double `:`.
        assert_eq!(ResourceLocation::parse("minecraft:"), None);
        assert_eq!(ResourceLocation::parse("Stone"), None);
        assert_eq!(ResourceLocation::parse("mine:craft:stone"), None);
        assert_eq!(ResourceLocation::parse("minecraft:stone block"), None);

        // `read_resource_location_checked` : l'erreur Vanilla pointe au début.
        let mut r = StringReader::new("minecraft:stone");
        assert_eq!(r.read_resource_location_checked().unwrap().path, "stone");
        let mut r = StringReader::new("BadName");
        let e = r.read_resource_location_checked().unwrap_err();
        assert_eq!(e.message, "Invalid ID");
        assert_eq!(e.cursor, Some(0));
        assert_eq!(r.cursor(), 0, "curseur reculé sur syntaxe invalide");
        let mut r = StringReader::new("minecraft:");
        assert_eq!(
            r.read_resource_location_checked().unwrap_err().message,
            "Invalid ID"
        );

        // `read_resource_or_tag` : `#` → tag.
        let mut r = StringReader::new("#minecraft:planks");
        assert_eq!(
            r.read_resource_or_tag().unwrap(),
            ResourceOrTag::Tag(ResourceLocation {
                namespace: "minecraft".into(),
                path: "planks".into()
            })
        );
        let mut r = StringReader::new("#planks");
        assert_eq!(r.read_resource_or_tag().unwrap().location().path, "planks");
        assert!(r.read_resource_or_tag().is_err());
    }

    #[test]
    fn resource_location_scan_incomplet() {
        // Le scan brut (utilisé par `types.rs`) s'arrête sur les caractères
        // refusés et accepte tout ce qui reste.
        let mut r = StringReader::new("minecraft:stone");
        assert_eq!(r.read_resource_location(), "minecraft:stone");
        assert!(!r.can_read());

        let mut r = StringReader::new("stone#tag");
        assert_eq!(r.read_resource_location(), "stone");
        assert_eq!(r.remaining(), "#tag");
    }
}
