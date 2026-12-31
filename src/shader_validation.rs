//! Validation des shaders WGSL du moteur (tests uniquement).
//!
//! `cargo check` ne lit pas les `include_str!` WGSL : ces tests parsent et
//! valident chaque shader avec naga 0.20 (la version utilisée par wgpu 0.20),
//! pour détecter une erreur de syntaxe/typage avant de lancer le jeu.

/// Parse + valide une source WGSL. Renvoie le message d'erreur naga formaté.
fn validate_wgsl(name: &str, source: &str) {
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|e| panic!("[{name}] parse WGSL : {}", e.emit_to_string(source)));
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    );
    validator
        .validate(&module)
        .unwrap_or_else(|e| panic!("[{name}] validation WGSL : {e:?}"));
}

#[test]
fn tous_les_shaders_wgsl_compilent() {
    let shaders: [(&str, &str); 19] = [
        ("shader", include_str!("shader.wgsl")),
        ("player", include_str!("player.wgsl")),
        ("gui", include_str!("gui.wgsl")),
        ("crosshair", include_str!("crosshair.wgsl")),
        ("outline", include_str!("outline.wgsl")),
        ("destroy", include_str!("destroy.wgsl")),
        (
            "entity",
            include_str!("render/entity/entity.wgsl"),
        ),
        (
            "entity_glow",
            crate::render::entity::ENTITY_GLOW_WGSL,
        ),
        (
            "entity_emissive",
            crate::render::entity::ENTITY_EMISSIVE_WGSL,
        ),
        (
            "entity_energy_swirl",
            crate::render::entity::ENTITY_SWIRL_WGSL,
        ),
        ("sky", include_str!("render/sky.wgsl")),
        ("clouds", include_str!("render/clouds.wgsl")),
        ("weather", include_str!("render/weather.wgsl")),
        ("particles", include_str!("render/particles.wgsl")),
        ("shadow", include_str!("render/shadow.wgsl")),
        ("overlay", include_str!("render/overlay.wgsl")),
        ("panorama", include_str!("render/panorama.wgsl")),
        (
            "block_entity",
            crate::render::block_entity::BLOCK_ENTITY_WGSL,
        ),
        ("lod", crate::render::lod_render::LOD_WGSL),
    ];
    for (name, source) in shaders {
        validate_wgsl(name, source);
    }
}
