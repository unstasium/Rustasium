// command/block_predicate.rs — `BlockStateParser` / `BlockInput` /
// `BlockPredicateArgument` (1.20.1) : lecture des entrées de bloc
// (`<bloc>[<états>]{<nbt>}`) et des prédicats de bloc
// (`<bloc>[<états>]{<nbt>}` ou `#<tag>[<états>]{<nbt>}`).
//
// Portage de `net.minecraft.commands.arguments.blocks` :
//   - `BlockStateParser.parseForBlock`  → [`parse_block_input`] (`BlockStateArgument`) ;
//   - `BlockStateParser.parseForTesting` → [`parse_block_predicate`]
//     (`BlockPredicateArgument`, tags autorisés) ;
//   - `BlockInput`            → [`BlockInput`] (état posé : bloc + propriétés
//     **définies** + NBT optionnel) ;
//   - `BlockPredicateArgument.BlockPredicate` / `TagPredicate` →
//     [`BlockPredicate`] (`test(BlockInWorld)` : bloc ou tag, propriétés,
//     `NbtUtils.compareNbt` sur le block entity).
//
// Les erreurs reprennent les clés et les arguments exacts de
// `BlockStateParser` (messages `en_us.json` de 1.20.1).
//
// Écarts documentés :
// - le registre de **tags de blocs** du moteur est limité : tags reconstruits
//   du worldgen (`world::gen::tags`) et tags d'items homonymes entièrement
//   composés de blocs (`minecraft_data::tag_items`). Un tag Vanilla absent de
//   ces deux sources échoue au parse avec `arguments.block.tag.unknown`
//   (Vanilla l'accepterait) ;
// - les erreurs de propriétés d'un prédicat `#tag` nomment l'identifiant du
//   tag (`BlockStateParser` laisse l'identifiant vide `minecraft:`) ;
// - `argument.block.property.novalue` reprend l'ordre exact des arguments Java
//   (identifiant puis nom de propriété), y compris l'inversion visible dans le
//   message anglais ;
// - `Block.updateFromNeighbourShapes` (formes de connexion des murs, clôtures…)
//   n'est pas appliqué à la pose : l'état est posé tel quel (comportement déjà
//   en place pour `/setblock`).
use mc_anvil::nbt::Tag as NbtTag;

use super::commands::{fmt_msg, msg, nbt_matches_pattern, SnbtParser};
use super::dispatcher::CommandSyntaxException;
use super::parser::StringReader;

/// `BlockInput` (`BlockStateArgument`) : état de bloc à **poser** — bloc,
/// propriétés définies (`getDefinedProperties`) et NBT optionnel (chargé dans
/// le block entity à la pose, cf. `BlockInput.place`).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockInput {
    /// ID du bloc (`BlockState.getBlock`).
    pub block: u16,
    /// Nom du bloc sans préfixe `minecraft:` (affichage/métadonnées).
    pub name: String,
    /// État résolu : état par défaut + propriétés définies (`getState`).
    pub state: u16,
    /// Propriétés **définies** dans la commande (`BlockInput.getDefinedProperties`).
    pub props: Vec<(String, String)>,
    /// NBT du block entity (`BlockInput.tag`, `TagParser.readStruct`).
    pub nbt: Option<NbtTag>,
}

impl BlockInput {
    /// `BlockInput.test` sans NBT : même bloc et mêmes valeurs pour les
    /// propriétés définies (les propriétés omises sont ignorées).
    pub fn matches_state(&self, state: u16) -> bool {
        if crate::world::block::block_of_state(state) != self.block {
            return false;
        }
        self.props.iter().all(|(name, value)| {
            crate::world::block::property(state, name) == Some(value.as_str())
        })
    }
}

/// `BlockPredicateArgument.Result` : prédicat de bloc — un bloc précis
/// ([`BlockPredicate::Block`]) ou un tag de blocs ([`BlockPredicate::Tag`]),
/// avec propriétés et NBT optionnel.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockPredicate {
    /// `BlockPredicateArgument.BlockPredicate` : bloc + propriétés définies.
    Block(BlockInput),
    /// `BlockPredicateArgument.TagPredicate` : tag + propriétés « vagues »
    /// (chaque bloc du tag doit exposer la propriété avec cette valeur).
    Tag {
        /// Identifiant complet du tag (`minecraft:logs`).
        tag: String,
        props: Vec<(String, String)>,
        nbt: Option<NbtTag>,
    },
}

impl BlockPredicate {
    /// `Result.test(BlockInWorld)` sans le NBT : bloc/tag + propriétés.
    pub fn matches_state(&self, state: u16) -> bool {
        match self {
            BlockPredicate::Block(input) => input.matches_state(state),
            BlockPredicate::Tag { props, .. } => {
                let block = crate::world::block::block_of_state(state);
                if !tag_contains(self, block) {
                    return false;
                }
                // `TagPredicate.test` : chaque propriété « vague » doit exister
                // sur le bloc, accepter la valeur et correspondre à l'état.
                props.iter().all(|(name, value)| {
                    crate::world::block::property(state, name) == Some(value.as_str())
                })
            }
        }
    }

    /// `Result.requiresNbt()` : le test doit comparer le NBT du block entity.
    pub fn requires_nbt(&self) -> bool {
        match self {
            BlockPredicate::Block(input) => input.nbt.is_some(),
            BlockPredicate::Tag { nbt, .. } => nbt.is_some(),
        }
    }

    /// `Result.test(BlockInWorld)` complet : état + `NbtUtils.compareNbt`
    /// (`motif`, `saveWithFullMetadata` du block entity, correspondance
    /// partielle). Sans block entity, un prédicat à NBT ne passe pas.
    pub fn test(&self, state: u16, block_entity_nbt: Option<&NbtTag>) -> bool {
        if !self.matches_state(state) {
            return false;
        }
        let pattern = match self {
            BlockPredicate::Block(input) => input.nbt.as_ref(),
            BlockPredicate::Tag { nbt, .. } => nbt.as_ref(),
        };
        match pattern {
            None => true,
            Some(pattern) => match block_entity_nbt {
                Some(target) => nbt_matches_pattern(pattern, target),
                None => false,
            },
        }
    }
}

/// `BlockStateParser.TagPredicate.test` : `blockstate.is(holderSet)`.
fn tag_contains(predicate: &BlockPredicate, block: u16) -> bool {
    let BlockPredicate::Tag { tag, .. } = predicate else {
        return false;
    };
    tag_block_ids(tag).is_some_and(|blocks| blocks.contains(&block))
}

/// Blocs d'un tag de blocs (`HolderSet<Block>`), `None` si le tag est inconnu
/// du registre du moteur (écart documenté : registre limité).
pub fn tag_block_ids(tag: &str) -> Option<Vec<u16>> {
    // `world::gen::tags` accepte `minecraft:x`, `#x` et `x`.
    let mut blocks = crate::world::gen::tags::tag_blocks(tag);
    // Tags d'items homonymes : seules les entrées ayant un bloc homonyme
    // comptent (un tag d'items purs comme `arrows` n'est pas un tag de blocs).
    let short = tag.trim_start_matches('#').strip_prefix("minecraft:").unwrap_or(tag);
    if let Some(items) = crate::minecraft_data::tag_items(short) {
        for id in items {
            let Some(name) = crate::minecraft_data::item_name_by_id(*id) else {
                continue;
            };
            if let Some(block) = crate::minecraft_data::id_by_name(name) {
                if !blocks.contains(&block) {
                    blocks.push(block);
                }
            }
        }
    }
    if blocks.is_empty() {
        None
    } else {
        Some(blocks)
    }
}

// ── Parsing (`BlockStateParser`) ────────────────────────────────────────────

/// `BlockStateParser.parseForBlock(..., allowNbt = true)` : bloc + propriétés
/// + NBT, **sans** tag (`argument.block.tag.disallowed`).
pub fn parse_block_input(reader: &mut StringReader) -> Result<BlockInput, CommandSyntaxException> {
    let parsed = parse_common(reader, false)?;
    let block = parsed.block.ok_or_else(|| {
        // `parseForBlock` ne produit jamais de tag : la branche est inatteignable.
        reader.error(msg(
            "argument.block.tag.disallowed",
            "Tags aren't allowed here, only actual blocks",
        ))
    })?;
    Ok(block_input_of(parsed, block))
}

/// `BlockStateParser.parseForTesting(..., allowNbt = true)` : bloc **ou** tag,
/// propriétés et NBT (`BlockPredicateArgument.parse`).
pub fn parse_block_predicate(
    reader: &mut StringReader,
) -> Result<BlockPredicate, CommandSyntaxException> {
    let parsed = parse_common(reader, true)?;
    if let Some(tag) = parsed.tag {
        Ok(BlockPredicate::Tag {
            tag,
            props: parsed.props,
            nbt: parsed.nbt,
        })
    } else {
        let block = parsed.block.ok_or_else(|| reader.error("Invalid block"))?;
        Ok(BlockPredicate::Block(block_input_of(parsed, block)))
    }
}

/// Construit le `BlockInput` (état = défaut + propriétés définies).
fn block_input_of(parsed: Parsed, block: u16) -> BlockInput {
    let refs: Vec<(&str, &str)> = parsed
        .props
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let state = crate::world::block::state_with(block, &refs)
        .unwrap_or_else(|| crate::world::block::default_state(block));
    BlockInput {
        block,
        name: crate::minecraft_data::block_name(block).to_string(),
        state,
        props: parsed.props,
        nbt: parsed.nbt,
    }
}

/// Résultat brut de `BlockStateParser` (soit un bloc, soit un tag).
struct Parsed {
    block: Option<u16>,
    tag: Option<String>,
    props: Vec<(String, String)>,
    nbt: Option<NbtTag>,
}

/// Corps de `BlockStateParser.parse` : `#<tag>[…]` ou `<bloc>[…]`, puis `{…}`.
fn parse_common(
    reader: &mut StringReader,
    allow_tags: bool,
) -> Result<Parsed, CommandSyntaxException> {
    let mut out = Parsed {
        block: None,
        tag: None,
        props: Vec::new(),
        nbt: None,
    };
    if reader.peek() == Some('#') {
        if !allow_tags {
            // `BlockStateParser.ERROR_NO_TAGS_ALLOWED`.
            return Err(reader.error(msg(
                "argument.block.tag.disallowed",
                "Tags aren't allowed here, only actual blocks",
            )));
        }
        reader.skip();
        let start = reader.cursor();
        let location = reader.read_resource_location_checked()?;
        let id = location.to_string();
        // `BlockStateParser.readTag` : `ERROR_UNKNOWN_TAG` si le tag est absent
        // du registre (écart documenté : registre du moteur limité).
        if tag_block_ids(&id).is_none() {
            reader.set_cursor(start);
            return Err(reader.error(fmt_msg(
                "arguments.block.tag.unknown",
                "Unknown block tag '%s'",
                &[id.clone()],
            )));
        }
        if reader.peek() == Some('[') {
            out.props = read_vague_properties(reader, &id)?;
        }
        out.tag = Some(id);
    } else {
        let start = reader.cursor();
        let location = reader.read_resource_location_checked()?;
        let id = location.to_string();
        // `BlockStateParser.readBlock` : `ERROR_UNKNOWN_BLOCK` (le registre du
        // moteur ne contient que les blocs `minecraft:`).
        let block = (location.namespace == "minecraft")
            .then(|| crate::minecraft_data::id_by_name(&location.path))
            .flatten();
        let Some(block) = block else {
            reader.set_cursor(start);
            return Err(reader.error(fmt_msg(
                "argument.block.id.invalid",
                "Unknown block type '%s'",
                &[id],
            )));
        };
        out.block = Some(block);
        if reader.peek() == Some('[') {
            out.props = read_properties(reader, &id, block)?;
        }
    }
    // `allowNbt = true` dans les deux arguments Java (`BlockStateArgument` et
    // `BlockPredicateArgument`) : un `{` ouvre le NBT du block entity.
    if reader.peek() == Some('{') {
        out.nbt = Some(read_nbt(reader)?);
    }
    Ok(out)
}

/// `TagParser.readStruct` : compound SNBT (`{…}`).
fn read_nbt(reader: &mut StringReader) -> Result<NbtTag, CommandSyntaxException> {
    let start = reader.cursor();
    let (tag, consumed) = SnbtParser::parse_value_prefix(reader.remaining())?;
    if !matches!(tag, NbtTag::Compound(_)) {
        reader.set_cursor(start);
        return Err(reader.error(msg("argument.nbt.expected.value", "Expected value")));
    }
    reader.set_cursor(start + consumed);
    Ok(tag)
}

/// `BlockStateParser.readProperties` : `[clé=valeur,…]` validé contre la
/// définition d'états du bloc.
fn read_properties(
    reader: &mut StringReader,
    id: &str,
    block: u16,
) -> Result<Vec<(String, String)>, CommandSyntaxException> {
    reader.skip();
    reader.skip_whitespace();
    let mut props: Vec<(String, String)> = Vec::new();
    loop {
        if reader.can_read() && reader.peek() != Some(']') {
            reader.skip_whitespace();
            let name_start = reader.cursor();
            let name = reader.read_string()?;
            if !block_has_property(block, &name) {
                reader.set_cursor(name_start);
                return Err(reader.error(fmt_msg(
                    "argument.block.property.unknown",
                    "Block %s does not have property '%s'",
                    &[id.to_string(), name],
                )));
            }
            if props.iter().any(|(key, _)| *key == name) {
                reader.set_cursor(name_start);
                // `ERROR_DUPLICATE_PROPERTY.create(id, name)` : le composant
                // reçoit (nom, identifiant).
                return Err(reader.error(fmt_msg(
                    "argument.block.property.duplicate",
                    "Property '%s' can only be set once for block %s",
                    &[name, id.to_string()],
                )));
            }
            reader.skip_whitespace();
            if !reader.can_read() || reader.peek() != Some('=') {
                // `ERROR_EXPECTED_VALUE.create(id, name)` (ordre Java).
                return Err(reader.error(fmt_msg(
                    "argument.block.property.novalue",
                    "Expected value for property '%s' on block %s",
                    &[id.to_string(), name],
                )));
            }
            reader.skip();
            reader.skip_whitespace();
            let value_start = reader.cursor();
            let value = reader.read_string()?;
            if !block_property_accepts(block, &name, &value) {
                reader.set_cursor(value_start);
                return Err(reader.error(fmt_msg(
                    "argument.block.property.invalid",
                    "Block %s does not accept '%s' for %s property",
                    &[id.to_string(), value, name],
                )));
            }
            props.push((name, value));
            reader.skip_whitespace();
            if !reader.can_read() {
                continue;
            }
            if reader.peek() == Some(',') {
                reader.skip();
                continue;
            }
            if reader.peek() != Some(']') {
                return Err(reader.error(msg(
                    "argument.block.property.unclosed",
                    "Expected closing ] for block state properties",
                )));
            }
        }
        if reader.can_read() {
            reader.skip();
            return Ok(props);
        }
        return Err(reader.error(msg(
            "argument.block.property.unclosed",
            "Expected closing ] for block state properties",
        )));
    }
}

/// `BlockStateParser.readVagueProperties` : `[clé=valeur,…]` pour un tag
/// (aucune validation : la propriété est vérifiée par bloc au test).
fn read_vague_properties(
    reader: &mut StringReader,
    id: &str,
) -> Result<Vec<(String, String)>, CommandSyntaxException> {
    reader.skip();
    let mut value_start = None;
    reader.skip_whitespace();
    let mut props: Vec<(String, String)> = Vec::new();
    loop {
        if reader.can_read() && reader.peek() != Some(']') {
            reader.skip_whitespace();
            let name_start = reader.cursor();
            let name = reader.read_string()?;
            if props.iter().any(|(key, _)| *key == name) {
                reader.set_cursor(name_start);
                return Err(reader.error(fmt_msg(
                    "argument.block.property.duplicate",
                    "Property '%s' can only be set once for block %s",
                    &[name, id.to_string()],
                )));
            }
            reader.skip_whitespace();
            if !reader.can_read() || reader.peek() != Some('=') {
                return Err(reader.error(fmt_msg(
                    "argument.block.property.novalue",
                    "Expected value for property '%s' on block %s",
                    &[id.to_string(), name],
                )));
            }
            reader.skip();
            reader.skip_whitespace();
            let start = reader.cursor();
            let value = reader.read_string()?;
            value_start = Some(start);
            props.push((name, value));
            reader.skip_whitespace();
            if !reader.can_read() {
                continue;
            }
            value_start = None;
            if reader.peek() == Some(',') {
                reader.skip();
                continue;
            }
            if reader.peek() != Some(']') {
                return Err(unclosed(reader, value_start));
            }
        }
        if reader.can_read() {
            reader.skip();
            return Ok(props);
        }
        return Err(unclosed(reader, value_start));
    }
}

/// `ERROR_EXPECTED_END_OF_PROPERTIES` — pour les propriétés « vagues », le
/// curseur recule sur la dernière valeur lue (`readVagueProperties`).
fn unclosed(reader: &mut StringReader, value_start: Option<usize>) -> CommandSyntaxException {
    if let Some(start) = value_start {
        reader.set_cursor(start);
    }
    reader.error(msg(
        "argument.block.property.unclosed",
        "Expected closing ] for block state properties",
    ))
}

/// Le bloc expose-t-il cette propriété (`StateDefinition.getProperty`) ?
fn block_has_property(block: u16, name: &str) -> bool {
    crate::world::block::state_properties(crate::world::block::default_state(block))
        .iter()
        .any(|(key, _)| key == name)
}

/// `Property.getValue(valeur)` : la valeur est-elle permise pour cette
/// propriété (`BlockStateParser.setValue`) — `state_with` encode les valeurs
/// possibles de `blocks.json` et refuse une valeur inconnue.
fn block_property_accepts(block: u16, name: &str, value: &str) -> bool {
    crate::world::block::state_with(block, &[(name, value)]).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_input(raw: &str) -> Result<BlockInput, CommandSyntaxException> {
        let mut r = StringReader::new(raw);
        parse_block_input(&mut r)
    }

    fn parse_pred(raw: &str) -> Result<BlockPredicate, CommandSyntaxException> {
        let mut r = StringReader::new(raw);
        parse_block_predicate(&mut r)
    }

    #[test]
    fn bloc_simple_et_etats() {
        assert!(crate::minecraft_data::init(), "minecraft_data_json absent");
        let input = parse_input("stone").unwrap();
        assert_eq!(input.name, "stone");
        assert_eq!(input.props, Vec::new());
        assert!(input.nbt.is_none());

        // `oak_stairs[facing=east,half=bottom]` : état résolu par le registre.
        let input = parse_input("oak_stairs[facing=east,half=top]").unwrap();
        assert_eq!(
            input.props,
            vec![
                ("facing".to_string(), "east".to_string()),
                ("half".to_string(), "top".to_string())
            ]
        );
        let state = input.state;
        assert_eq!(
            crate::world::block::property(state, "facing"),
            Some("east")
        );
        assert_eq!(crate::world::block::property(state, "half"), Some("top"));
        // Propriétés omises : valeurs par défaut.
        assert_eq!(
            crate::world::block::property(state, "shape").is_some(),
            true
        );
    }

    #[test]
    fn erreurs_de_proprietes_vanilla() {
        assert!(crate::minecraft_data::init());
        assert_eq!(
            parse_input("nope").unwrap_err().message,
            "Unknown block type 'minecraft:nope'"
        );
        assert_eq!(
            parse_input("stone[level=1]").unwrap_err().message,
            "Block minecraft:stone does not have property 'level'"
        );
        assert_eq!(
            parse_input("oak_stairs[facing=east,facing=west]")
                .unwrap_err()
                .message,
            "Property 'facing' can only be set once for block minecraft:oak_stairs"
        );
        assert_eq!(
            parse_input("oak_stairs[half=middle]").unwrap_err().message,
            "Block minecraft:oak_stairs does not accept 'middle' for half property"
        );
        // Ordre exact des arguments Java (identifiant puis propriété).
        assert_eq!(
            parse_input("oak_stairs[facing]").unwrap_err().message,
            "Expected value for property 'minecraft:oak_stairs' on block facing"
        );
        assert_eq!(
            parse_input("oak_stairs[facing=east").unwrap_err().message,
            "Expected closing ] for block state properties"
        );
    }

    #[test]
    fn predicat_bloc_tag_et_nbt() {
        assert!(crate::minecraft_data::init());
        // Tag : `logs` couvre oak_log.
        let pred = parse_pred("#minecraft:logs").unwrap();
        let oak_log = crate::minecraft_data::id_by_name("oak_log").unwrap();
        let stone = crate::minecraft_data::id_by_name("stone").unwrap();
        assert!(pred.matches_state(crate::world::block::default_state(oak_log)));
        assert!(!pred.matches_state(crate::world::block::default_state(stone)));
        assert!(!pred.requires_nbt());

        // Tag inconnu : erreur Vanilla.
        assert_eq!(
            parse_pred("#minecraft:zzz_inconnu").unwrap_err().message,
            "Unknown block tag 'minecraft:zzz_inconnu'"
        );

        // NBT partiel (`NbtUtils.compareNbt`) + états.
        let pred = parse_pred("chest{Items:[{Count:1b}]}").unwrap();
        assert!(pred.requires_nbt());
        let chest = crate::minecraft_data::id_by_name("chest").unwrap();
        let state = crate::world::block::default_state(chest);
        let nbt = mc_anvil::nbt::Tag::Compound(vec![(
            "Items".into(),
            NbtTag::List {
                elem_type: 10,
                items: vec![NbtTag::Compound(vec![
                    ("Count".into(), NbtTag::Byte(1)),
                    ("Slot".into(), NbtTag::Byte(0)),
                ])],
            },
        )]);
        assert!(!pred.test(state, None), "sans block entity : échec");
        assert!(pred.test(state, Some(&nbt)));
    }

    #[test]
    fn input_refuse_les_tags() {
        assert!(crate::minecraft_data::init());
        assert_eq!(
            parse_input("#logs").unwrap_err().message,
            "Tags aren't allowed here, only actual blocks"
        );
    }
}
