// render/entity/model.rs - Port de `net.minecraft.client.model.geom.ModelPart` (1.20.1).
//
// Un `ModelPart` est un pivot (origine en unités modèle, 16 = 1 bloc, `y` vers
// le bas comme Vanilla) portant des cubes et des enfants. Chaque cube est
// déplié selon le schéma UV exact de `ModelPart.Cube` / `ModelPart.Polygon` :
//
//   DOWN  (-Y) : u ∈ [u+d,     u+d+w    ], v ∈ [v,   v+d  ]
//   UP    (+Y) : u ∈ [u+d+w,   u+d+2w   ], v ∈ [v,   v+d  ]
//   WEST  (-X) : u ∈ [u,       u+d      ], v ∈ [v+d, v+d+h]
//   NORTH (-Z) : u ∈ [u+d,     u+d+w    ], v ∈ [v+d, v+d+h]
//   EAST  (+X) : u ∈ [u+d+w,   u+d+w+d  ], v ∈ [v+d, v+d+h]
//   SOUTH (+Z) : u ∈ [u+d+w+d, u+d+w+d+w], v ∈ [v+d, v+d+h]
//
// avec `u,v` = `texOffs`, `w` = taille x, `h` = taille y, `d` = taille z.
// `mirror` échange les bornes x du cube puis inverse l'ordre des sommets du
// polygone (comme `Polygon`) : le mapping UV est retourné horizontalement et le
// winding reste sortant.
//
// La géométrie est pure (aucun accès GPU) : `model_vertices` produit directement
// des `EntityVertex` en espace monde, testables sans device.
use super::EntityVertex;
use cgmath::{Matrix4, Point3, Rad, SquareMatrix, Transform};

/// Matrice de transformation (espace modèle → parent, puis monde).
pub type Mat4 = Matrix4<f32>;

/// Unités modèle par bloc (`ModelPart.translateAndRotate` divise par 16).
pub const UNITS_PER_BLOCK: f32 = 16.0;

/// Les 6 faces d'un cube, dans l'ordre de `ModelPart.Cube` (DOWN, UP, WEST,
/// NORTH, EAST, SOUTH).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Down,
    Up,
    West,
    North,
    East,
    South,
}

impl Face {
    /// Les 6 faces dans l'ordre Vanilla (DOWN, UP, WEST, NORTH, EAST, SOUTH).
    pub const ALL: [Face; 6] = [
        Face::Down,
        Face::Up,
        Face::West,
        Face::North,
        Face::East,
        Face::South,
    ];

    /// Index dans [`Face::ALL`].
    pub fn index(self) -> usize {
        match self {
            Face::Down => 0,
            Face::Up => 1,
            Face::West => 2,
            Face::North => 3,
            Face::East => 4,
            Face::South => 5,
        }
    }
}

/// Boîte d'un `ModelPart` : bornes dans l'espace du pivot (unités modèle, y vers
/// le bas) + dépliage UV (`texOffs`, `mirror`, gonflement).
#[derive(Clone, Debug, PartialEq)]
pub struct Cube {
    /// Coin minimum (`addBox` x, y, z), **non gonflé**.
    pub min: [f32; 3],
    /// Coin maximum (`min + taille`), **non gonflé**.
    pub max: [f32; 3],
    /// Origine UV dans la texture (`texOffs`).
    /// Origine UV dans la texture (`texOffs`), **signée** : certains modèles
    /// Vanilla utilisent un `texOffs` négatif (ailes du dragon `-56`, nageoires
    /// de saumon `-4`, poisson-globe `-3`, morue/tropical `-6`/`-5`) dont le
    /// dépliage retombe sur des texels valides après `u + d` ou par bouclage.
    pub tex_offs: [i32; 2],
    /// `CubeListBuilder.mirror()` : bornes x échangées + ordre des sommets inversé.
    pub mirror: bool,
    /// Gonflement uniforme historique (`CubeDeformation`, ex. chapeau +0.5) :
    /// égal à `grow[0]` ; la géométrie est étendue selon [`Self::grow`], le
    /// rectangle UV reste celui de la boîte non gonflée.
    pub inflate: f32,
    /// Gonflement par axe (`CubeDeformation(growX, growY, growZ)` — 1.20.1
    /// autorise les déformations non uniformes, ex. pattes bébé des équidés
    /// `extend(0, 5.5, 0)`). Chaque face étend ses bornes X/Y/Z de la
    /// composante correspondante (`ModelPart.Cube` : `x0 = maxX + growX`,
    /// `y0 = minY − growY`, etc.).
    pub grow: [f32; 3],
}

impl Cube {
    /// Cube non gonflé (`addBox(texOffs, x, y, z, w, h, d)`).
    pub fn new(tex_offs: [i32; 2], min: [f32; 3], size: [f32; 3]) -> Self {
        Self {
            min,
            max: [min[0] + size[0], min[1] + size[1], min[2] + size[2]],
            tex_offs,
            mirror: false,
            inflate: 0.0,
            grow: [0.0; 3],
        }
    }

    /// Cube gonflé uniformément (`CubeDeformation.extend(amount)`).
    pub fn inflated(tex_offs: [i32; 2], min: [f32; 3], size: [f32; 3], inflate: f32) -> Self {
        Self {
            inflate,
            grow: [inflate; 3],
            ..Self::new(tex_offs, min, size)
        }
    }

    /// Cube gonflé par axe (`CubeDeformation(growX, growY, growZ)`).
    pub fn inflated_xyz(
        tex_offs: [i32; 2],
        min: [f32; 3],
        size: [f32; 3],
        grow: [f32; 3],
    ) -> Self {
        Self {
            inflate: grow[0],
            grow,
            ..Self::new(tex_offs, min, size)
        }
    }

    /// Cube mirroité (`CubeListBuilder.mirror()`).
    pub fn mirrored(mut self) -> Self {
        self.mirror = true;
        self
    }

    /// Taille non gonflée (x, y, z) : sert au dépliage UV.
    pub fn size(&self) -> [f32; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }

    /// Bouclage des coordonnées UV en texels lorsqu'un `texOffs` négatif
    /// (ou un dépliage `u + d`) produit des valeurs négatives : Vanilla
    /// échantillonne les textures d'entités avec `GL_REPEAT`. Le cas courant
    /// (intervalle entièrement `≤ 0`, ex. nageoire `[-2, 0]` ou aile
    /// `[-56, 0]`) est translaté de `+taille` (`[taille-2, taille]`), ce qui
    /// équivaut exactement au bouclage. Un intervalle à cheval sur 0 n'est pas
    /// présent dans les modèles 1.20.1 (repli `rem_euclid` documenté).
    fn wrap_texel_pair(a: f32, b: f32, size: f32) -> (f32, f32) {
        if a <= 0.0 && b <= 0.0 && (a < 0.0 || b < 0.0) {
            (a + size, b + size)
        } else if a < 0.0 || b < 0.0 {
            (a.rem_euclid(size), b.rem_euclid(size))
        } else {
            (a, b)
        }
    }

    /// Bornes UV de la face en texels, exactement comme `ModelPart.Cube` :
    /// `(u0, u1, v0, v1)` — `v0` peut être supérieur à `v1` (face UP).
    fn uv_bounds(&self, face: Face) -> (f32, f32, f32, f32) {
        let [u, v] = [self.tex_offs[0] as f32, self.tex_offs[1] as f32];
        let [w, h, d] = self.size();
        match face {
            // f5, f6 / f10, f11
            Face::Down => (u + d, u + d + w, v, v + d),
            // f6, f7 / f11, f10
            Face::Up => (u + d + w, u + d + 2.0 * w, v + d, v),
            // f4, f5 / f11, f12
            Face::West => (u, u + d, v + d, v + d + h),
            // f5, f6 / f11, f12
            Face::North => (u + d, u + d + w, v + d, v + d + h),
            // f6, f8 / f11, f12
            Face::East => (u + d + w, u + d + w + d, v + d, v + d + h),
            // f8, f9 / f11, f12
            Face::South => (u + d + w + d, u + d + w + d + w, v + d, v + d + h),
        }
    }

    /// Rectangle UV normalisé d'une face : `(min, max)` dans `[0,1]²`.
    pub fn face_uv_rect(&self, face: Face, tex_size: [u32; 2]) -> ([f32; 2], [f32; 2]) {
        let (u0, u1, v0, v1) = self.uv_bounds(face);
        let (tw, th) = (tex_size[0] as f32, tex_size[1] as f32);
        let (u0, u1) = Self::wrap_texel_pair(u0, u1, tw);
        let (v0, v1) = Self::wrap_texel_pair(v0, v1, th);
        (
            [u0.min(u1) / tw, v0.min(v1) / th],
            [u0.max(u1) / tw, v0.max(v1) / th],
        )
    }

    /// Les 4 sommets (position locale, UV) d'une face, dans l'ordre du
    /// `Polygon` Vanilla : index 0 → (u1, v0), 1 → (u0, v0), 2 → (u0, v1),
    /// 3 → (u1, v1). Avec `mirror`, l'ordre est inversé en fin de construction
    /// (`Polygon` inverse le tableau après le remap).
    pub fn face_vertices(&self, face: Face, tex_size: [u32; 2]) -> [([f32; 3], [f32; 2]); 4] {
        // `mirror` échange les bornes x (gonflement compris), exactement comme
        // `ModelPart.Cube` : x0 = maxX + grow, x1 = minX − grow.
        let [gx, gy, gz] = self.grow;
        let (x0, x1) = if self.mirror {
            (self.max[0] + gx, self.min[0] - gx)
        } else {
            (self.min[0] - gx, self.max[0] + gx)
        };
        let (y0, y1) = (self.min[1] - gy, self.max[1] + gy);
        let (z0, z1) = (self.min[2] - gz, self.max[2] + gz);

        // Coins, même indexation que `ModelPart.Cube` :
        // 0=v7, 1=v, 2=v1, 3=v2, 4=v3, 5=v4, 6=v5, 7=v6.
        let p = [
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
        ];
        let (order, (u0, u1, v0, v1)) = match face {
            Face::Down => ([5, 4, 0, 1], self.uv_bounds(Face::Down)),
            Face::Up => ([2, 3, 7, 6], self.uv_bounds(Face::Up)),
            Face::West => ([0, 4, 7, 3], self.uv_bounds(Face::West)),
            Face::North => ([1, 0, 3, 2], self.uv_bounds(Face::North)),
            Face::East => ([5, 1, 2, 6], self.uv_bounds(Face::East)),
            Face::South => ([4, 5, 6, 7], self.uv_bounds(Face::South)),
        };
        let (tw, th) = (tex_size[0] as f32, tex_size[1] as f32);
        let (u0, u1) = Self::wrap_texel_pair(u0, u1, tw);
        let (v0, v1) = Self::wrap_texel_pair(v0, v1, th);
        let uv = |i: usize| match i {
            0 => [u1 / tw, v0 / th],
            1 => [u0 / tw, v0 / th],
            2 => [u0 / tw, v1 / th],
            _ => [u1 / tw, v1 / th],
        };

        let mut out = [([0.0f32; 3], [0.0f32; 2]); 4];
        for (i, &corner) in order.iter().enumerate() {
            out[i] = (p[corner], uv(i));
        }
        if self.mirror {
            out.reverse();
        }
        out
    }

    /// Émet les 24 sommets (6 faces) du cube transformés par `transform`.
    ///
    /// Les positions sont divisées par 16 ici, comme `ModelPart.Cube.compile`
    /// (`vertex.pos / 16`) : la chaîne de matrices (`ModelPart`) travaille en
    /// blocs (pivots `origin / 16`) et les sommets en unités modèle.
    fn emit(&self, out: &mut Vec<EntityVertex>, tex_size: [u32; 2], transform: Mat4) {
        for face in Face::ALL {
            for (position, uv) in self.face_vertices(face, tex_size) {
                let p = transform.transform_point(Point3::new(
                    position[0] / UNITS_PER_BLOCK,
                    position[1] / UNITS_PER_BLOCK,
                    position[2] / UNITS_PER_BLOCK,
                ));
                out.push(EntityVertex {
                    position: [p.x, p.y, p.z],
                    uv,
                    // Teinte blanche (Vanilla `renderToBuffer` 1,1,1,1) : l'attribut
                    // est réservé au flash de dégâts (`getWhiteOverlayProgress`).
                    tint: [1.0; 4],
                    // Plein ciel par défaut ; l'app remplace par la lumière réelle.
                    light: [0.0, 15.0],
                });
            }
        }
    }
}

/// Pose étendue d'une partie : rotation, décalage du pivot (unités modèle) et
/// échelle locale (autour du pivot). Sert aux animations qui translatent une
/// partie (lid de shulker) ou aux proportions bébé par partie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartPose {
    /// Rotation en **radians** (angle Java `setupAnim`), ordre Vanilla ZYX.
    pub rotation: [f32; 3],
    /// Décalage du pivot en unités modèle (`y` vers le bas comme Vanilla).
    pub offset: [f32; 3],
    /// Échelle locale autour du pivot.
    pub scale: [f32; 3],
    /// Échelle de groupe appliquée **avant** le pivot de la partie.
    ///
    /// Reproduit `PoseStack.scale(...)` d'un `AgeableListModel.renderToBuffer`
    /// (tête/corps bébé) : Vanilla applique l'échelle puis la translation de
    /// groupe avant `ModelPart.render`. Les parties non concernées gardent
    /// `[1.0; 3]`.
    pub pre_scale: [f32; 3],
    /// Translation de groupe en unités modèle, appliquée après `pre_scale`.
    pub pre_offset: [f32; 3],
    /// Visibilité (`ModelPart.visible`) : une partie invisible n'émet ni ses
    /// cubes ni ses descendants (`ModelPart.render`).
    pub visible: bool,
}

impl PartPose {
    /// Pose neutre (rotation nulle, pas de décalage, échelle 1, visible).
    pub const IDENTITY: PartPose = PartPose {
        rotation: [0.0; 3],
        offset: [0.0; 3],
        scale: [1.0; 3],
        pre_scale: [1.0; 3],
        pre_offset: [0.0; 3],
        visible: true,
    };

    /// Pose réduite à une rotation (chemin historique `setupAnim`).
    pub const fn rotation_only(rotation: [f32; 3]) -> Self {
        Self {
            rotation,
            offset: [0.0; 3],
            scale: [1.0; 3],
            pre_scale: [1.0; 3],
            pre_offset: [0.0; 3],
            visible: true,
        }
    }
}

impl Default for PartPose {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// Partie d'un modèle : pivot, rotation, cubes et enfants (hiérarchie
/// parent → enfant comme `ModelPart.render`).
#[derive(Clone, Debug, PartialEq)]
pub struct ModelPart {
    /// Pivot relatif au parent (unités modèle, y vers le bas).
    pub origin: [f32; 3],
    /// Rotation en degrés, ordre Vanilla `rotationZYX` (Z puis Y puis X).
    pub rotation: [f32; 3],
    /// Cubes portés par cette partie.
    pub cubes: Vec<Cube>,
    /// Enfants nommés (l'ordre d'insertion est l'ordre de rendu, comme Vanilla).
    pub children: Vec<(String, ModelPart)>,
}

impl ModelPart {
    /// Partie vide au pivot donné (unités modèle).
    pub fn new(origin: [f32; 3]) -> Self {
        Self {
            origin,
            rotation: [0.0; 3],
            cubes: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Rotation initiale (`PartPose.offsetAndRotation`), en degrés.
    pub fn rotated(mut self, rotation: [f32; 3]) -> Self {
        self.rotation = rotation;
        self
    }

    /// Ajoute un cube non gonflé (`addBox`).
    pub fn add_box(mut self, tex_offs: [i32; 2], min: [f32; 3], size: [f32; 3]) -> Self {
        self.cubes.push(Cube::new(tex_offs, min, size));
        self
    }

    /// Ajoute un cube mirroité (`CubeListBuilder.mirror().addBox(...)`).
    pub fn add_box_mirrored(mut self, tex_offs: [i32; 2], min: [f32; 3], size: [f32; 3]) -> Self {
        self.cubes.push(Cube::new(tex_offs, min, size).mirrored());
        self
    }

    /// Ajoute un cube gonflé (`CubeDeformation`, ex. chapeau).
    pub fn add_box_inflated(
        mut self,
        tex_offs: [i32; 2],
        min: [f32; 3],
        size: [f32; 3],
        inflate: f32,
    ) -> Self {
        self.cubes
            .push(Cube::inflated(tex_offs, min, size, inflate));
        self
    }

    /// Ajoute un cube gonflé par axe (`CubeDeformation(growX, growY, growZ)`).
    pub fn add_box_inflated_xyz(
        mut self,
        tex_offs: [i32; 2],
        min: [f32; 3],
        size: [f32; 3],
        grow: [f32; 3],
    ) -> Self {
        self.cubes
            .push(Cube::inflated_xyz(tex_offs, min, size, grow));
        self
    }

    /// Ajoute un enfant nommé (`addOrReplaceChild`).
    pub fn child(mut self, name: &str, child: ModelPart) -> Self {
        self.children.push((name.to_string(), child));
        self
    }

    /// Enfant par nom (`getChild`).
    pub fn get(&self, name: &str) -> Option<&ModelPart> {
        self.children
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p)
    }

    /// Enfant mutable par nom.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut ModelPart> {
        self.children
            .iter_mut()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p)
    }

    /// Remplace (ou ajoute) un enfant nommé, comme `addOrReplaceChild`.
    pub fn set_child(&mut self, name: &str, child: ModelPart) {
        match self.get_mut(name) {
            Some(slot) => *slot = child,
            None => self.children.push((name.to_string(), child)),
        }
    }

    /// Transformation locale de cette partie (pivot + rotation) relative au parent.
    pub fn local_transform(&self, parent: Mat4) -> Mat4 {
        // Rotations du builder en degrés ; le chemin animé travaille en radians.
        self.local_transform_rot(parent, self.rotation.map(f32::to_radians))
    }

    /// Transformation locale avec une rotation explicite (animation).
    pub fn local_transform_rotation(&self, parent: Mat4, rotation: [f32; 3]) -> Mat4 {
        self.local_transform_rot(parent, rotation)
    }

    /// Transformation locale avec rotation, décalage de pivot et échelle
    /// (animations étendues + proportions bébé).
    pub fn local_transform_pose(&self, parent: Mat4, pose: PartPose) -> Mat4 {
        let t = Matrix4::from_translation(cgmath::vec3(
            (self.origin[0] + pose.offset[0]) / UNITS_PER_BLOCK,
            (self.origin[1] + pose.offset[1]) / UNITS_PER_BLOCK,
            (self.origin[2] + pose.offset[2]) / UNITS_PER_BLOCK,
        ));
        // `Quaternionf.rotationZYX(z, y, x)` : R = Rz · Ry · Rx (radians).
        let r = Matrix4::from_angle_z(Rad(pose.rotation[2]))
            * Matrix4::from_angle_y(Rad(pose.rotation[1]))
            * Matrix4::from_angle_x(Rad(pose.rotation[0]));
        let s = Matrix4::from_nonuniform_scale(pose.scale[0], pose.scale[1], pose.scale[2]);
        // Groupe bébé : `S(pre_scale) · T(pre_offset)` appliqué avant le pivot,
        // exactement `PoseStack.scale(...).translate(...)` de Vanilla (la
        // translation reste en unités modèle avant la division par 16).
        let gt = Matrix4::from_translation(cgmath::vec3(
            pose.pre_offset[0] / UNITS_PER_BLOCK,
            pose.pre_offset[1] / UNITS_PER_BLOCK,
            pose.pre_offset[2] / UNITS_PER_BLOCK,
        ));
        let gs = Matrix4::from_nonuniform_scale(
            pose.pre_scale[0],
            pose.pre_scale[1],
            pose.pre_scale[2],
        );
        parent * gs * gt * t * r * s
    }

    /// Variante **radians** du chemin rotation-only (`part_rotation` renvoie
    /// des angles Java en radians ; les rotations de base du builder sont en
    /// degrés et converties avant l'appel).
    fn local_transform_rot(&self, parent: Mat4, rotation: [f32; 3]) -> Mat4 {
        let t = Matrix4::from_translation(cgmath::vec3(
            self.origin[0] / UNITS_PER_BLOCK,
            self.origin[1] / UNITS_PER_BLOCK,
            self.origin[2] / UNITS_PER_BLOCK,
        ));
        let r = Matrix4::from_angle_z(Rad(rotation[2]))
            * Matrix4::from_angle_y(Rad(rotation[1]))
            * Matrix4::from_angle_x(Rad(rotation[0]));
        parent * t * r
    }

    /// Rendu récursif avec les rotations du modèle (aucune animation).
    pub fn render(&self, out: &mut Vec<EntityVertex>, tex_size: [u32; 2], transform: Mat4) {
        self.render_posed(out, tex_size, transform, &|_, base| base);
    }

    /// Rendu récursif : `pose(nom, rotation_du_modèle)` retourne la rotation
    /// animée de chaque partie (`setupAnim`), sans jamais cloner le modèle.
    pub fn render_posed(
        &self,
        out: &mut Vec<EntityVertex>,
        tex_size: [u32; 2],
        transform: Mat4,
        pose: &dyn Fn(&str, [f32; 3]) -> [f32; 3],
    ) {
        self.render_named(out, tex_size, transform, pose, "");
    }

    fn render_named(
        &self,
        out: &mut Vec<EntityVertex>,
        tex_size: [u32; 2],
        parent: Mat4,
        pose: &dyn Fn(&str, [f32; 3]) -> [f32; 3],
        name: &str,
    ) {
        // `base` est fourni en radians (convention `setupAnim`).
        let base = self.rotation.map(f32::to_radians);
        let transform = self.local_transform_rot(parent, pose(name, base));
        for cube in &self.cubes {
            cube.emit(out, tex_size, transform);
        }
        for (child_name, child) in &self.children {
            child.render_named(out, tex_size, transform, pose, child_name);
        }
    }

    /// Rendu récursif avec pose étendue (rotation + décalage + échelles de
    /// partie et de groupe bébé).
    pub fn render_posed_extended(
        &self,
        out: &mut Vec<EntityVertex>,
        tex_size: [u32; 2],
        transform: Mat4,
        pose: &dyn Fn(&str, [f32; 3]) -> PartPose,
    ) {
        self.render_named_extended(out, tex_size, transform, pose, "");
    }

    /// Rend cette partie avec une pose racine explicite (rotation + décalage
    /// du pivot + échelle), puis ses enfants avec `child_pose`. Sert aux
    /// modèles dont `renderToBuffer` Java modifie directement `xRot/yRot/zRot`
    /// et `x/y/z` d'une partie et la rend plusieurs fois (`DragonModel` :
    /// 5 segments de cou en réutilisant `neck`, 12 segments de queue, tête à
    /// pivot déplacé).
    pub fn render_with_root_pose(
        &self,
        out: &mut Vec<EntityVertex>,
        tex_size: [u32; 2],
        parent: Mat4,
        root_pose: PartPose,
        child_pose: &dyn Fn(&str, [f32; 3]) -> PartPose,
    ) {
        if !root_pose.visible {
            return;
        }
        let transform = self.local_transform_pose(parent, root_pose);
        for cube in &self.cubes {
            cube.emit(out, tex_size, transform);
        }
        for (child_name, child) in &self.children {
            child.render_named_extended(out, tex_size, transform, child_pose, child_name);
        }
    }

    fn render_named_extended(
        &self,
        out: &mut Vec<EntityVertex>,
        tex_size: [u32; 2],
        parent: Mat4,
        pose: &dyn Fn(&str, [f32; 3]) -> PartPose,
        name: &str,
    ) {
        // `base` en radians, `PartPose.rotation` en radians.
        let base = self.rotation.map(f32::to_radians);
        let p = pose(name, base);
        // `ModelPart.render` : `if (this.visible)` englobe les cubes **et** les
        // enfants ; un parent invisible masque donc toute sa sous-arborescence.
        if !p.visible {
            return;
        }
        let transform = self.local_transform_pose(parent, p);
        for cube in &self.cubes {
            // L'échelle locale est déjà dans la matrice : `Cube::emit` reste
            // inchangé (division par 16 des sommets).
            cube.emit(out, tex_size, transform);
        }
        for (child_name, child) in &self.children {
            child.render_named_extended(out, tex_size, transform, pose, child_name);
        }
    }
}

/// Indices des quads d'un modèle : 4 sommets par face → 6 indices
/// (`0-1-2`, `0-2-3`), winding sortant conservé par la transformation monde.
pub fn quad_indices(vertex_count: usize) -> Vec<u32> {
    let quads = vertex_count / 4;
    let mut out = Vec::with_capacity(quads * 6);
    for q in 0..quads {
        let base = (q * 4) as u32;
        out.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    out
}

/// Géométrie complète d'un modèle (sommets monde + indices), testable sans GPU.
pub fn model_vertices(
    model: &ModelPart,
    tex_size: [u32; 2],
    transform: Mat4,
    pose: &dyn Fn(&str, [f32; 3]) -> [f32; 3],
) -> (Vec<EntityVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    model.render_posed(&mut vertices, tex_size, transform, pose);
    let indices = quad_indices(vertices.len());
    (vertices, indices)
}

/// Rend un modèle dans des tampons réutilisables en **ajoutant** ses sommets
/// et ses indices à partir de la longueur courante (`out_vertices.len()`).
/// Évite l'allocation d'un `Vec` par couche/entité dans les chemins chauds.
pub fn render_posed_extended_indices(
    model: &ModelPart,
    tex_size: [u32; 2],
    transform: Mat4,
    pose: &dyn Fn(&str, [f32; 3]) -> PartPose,
    out_vertices: &mut Vec<EntityVertex>,
    out_indices: &mut Vec<u32>,
) {
    let start = out_vertices.len();
    model.render_posed_extended(out_vertices, tex_size, transform, pose);
    let added = out_vertices.len() - start;
    debug_assert_eq!(added % 4, 0, "un modèle émet des quads de 4 sommets");
    let quads = added / 4;
    out_indices.reserve(quads * 6);
    for q in 0..quads {
        let base = start as u32 + (q * 4) as u32;
        out_indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Ajoute les indices de quads pour les sommets émis dans
/// `out_vertices[start..]` (4 sommets par face → 6 indices).
pub fn append_quad_indices(start: usize, out_vertices_len: usize, out_indices: &mut Vec<u32>) {
    let added = out_vertices_len.saturating_sub(start);
    debug_assert_eq!(added % 4, 0, "un modèle émet des quads de 4 sommets");
    let quads = added / 4;
    out_indices.reserve(quads * 6);
    for q in 0..quads {
        let base = start as u32 + (q * 4) as u32;
        out_indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Rend uniquement les cubes des parties nommées par `selected` (équivalent
/// `WardenEmissiveLayer.onlyDrawSelectedParts`, sans `skipDraw` mutable) :
/// la hiérarchie et les transformations des ancêtres sont conservées, seuls
/// les cubes des nœuds sélectionnés sont émis.
pub fn render_posed_parts_indices(
    model: &ModelPart,
    tex_size: [u32; 2],
    transform: Mat4,
    pose: &dyn Fn(&str, [f32; 3]) -> PartPose,
    selected: &[&str],
    out_vertices: &mut Vec<EntityVertex>,
    out_indices: &mut Vec<u32>,
) {
    fn visit(
        part: &ModelPart,
        parent: Mat4,
        pose: &dyn Fn(&str, [f32; 3]) -> PartPose,
        name: &str,
        selected: &[&str],
        out: &mut Vec<EntityVertex>,
        tex_size: [u32; 2],
    ) {
        let base = part.rotation.map(f32::to_radians);
        let p = pose(name, base);
        if !p.visible {
            return;
        }
        let transform = part.local_transform_pose(parent, p);
        if selected.contains(&name) {
            for cube in &part.cubes {
                cube.emit(out, tex_size, transform);
            }
        }
        for (child_name, child) in &part.children {
            visit(child, transform, pose, child_name, selected, out, tex_size);
        }
    }
    let start = out_vertices.len();
    visit(model, transform, pose, "", selected, out_vertices, tex_size);
    let added = out_vertices.len() - start;
    debug_assert_eq!(added % 4, 0, "un modèle émet des quads de 4 sommets");
    let quads = added / 4;
    out_indices.reserve(quads * 6);
    for q in 0..quads {
        let base = start as u32 + (q * 4) as u32;
        out_indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// Variante de [`model_vertices`] avec poses étendues (décalage/échelle).
pub fn model_vertices_ext(
    model: &ModelPart,
    tex_size: [u32; 2],
    transform: Mat4,
    pose: &dyn Fn(&str, [f32; 3]) -> PartPose,
) -> (Vec<EntityVertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    model.render_posed_extended(&mut vertices, tex_size, transform, pose);
    let indices = quad_indices(vertices.len());
    (vertices, indices)
}

/// Transformation modèle → monde, portée de `LivingEntityRenderer.render` :
/// `T(position) · Ry(180° − yaw) · S(−s, −s, s) · T(0, −1.5, 0)`.
///
/// La matrice s'applique aux **pivots** (`origin / 16`, cf. `ModelPart`) ; les
/// sommets des cubes sont divisés par 16 à l'émission (`Cube::emit`), exactement
/// comme `ModelPart.Cube.compile` (chaîne en blocs, sommets en unités modèle).
///
/// - `position` = pieds de l'entité : le modèle a les pieds à `y = 24` unités
///   (1.5 bloc), la translation les amène exactement sur `position` (Vanilla
///   utilise `−1.501` : les pieds reposent 0.001 au-dessus) ;
/// - `S(−g, −g, g)` reproduit `scale(-1, -1, 1)` puis
///   `XxxRenderer.scale(renderer_scale)` de Vanilla (déterminant +1, donc le
///   winding sortant des faces est conservé). `g` est l'échelle globale du
///   renderer : `data.scale` moins le facteur d'âge bébé 0.5 (les
///   `AgeableListModel` appliquent leurs proportions bébé par groupes dans
///   `renderToBuffer`, pas par une échelle globale), multipliée par
///   `renderer_baby_scale` pour les seuls renderers qui mettent un bébé à
///   l'échelle 0.5 (`VillagerRenderer`, `StriderRenderer`) ;
/// - `Ry(180° − yaw)` place l'avant du modèle (`−Z` local, face NORTH) vers
///   l'avant monde de l'entité (yaw 0 = +Z comme Vanilla).
pub fn world_transform(data: &super::EntityRenderData) -> Mat4 {
    world_transform_with_setup(data, None)
}

/// Variante `LivingEntityRenderer.setupRotations` pour une entité retournée
/// (`isEntityUpsideDown` : `Dinnerbone`/`Grumm`) : `T(pos) · Ry(180−yaw) ·
/// T(0, bbHeight + 0.1, 0) · Rz(180°) · S(−1,−1,1) · scale(renderer) ·
/// T(0,−1,501,0)` (l.199-204, l.95-97 du renderer 1.20.1).
pub fn world_transform_upside_down(data: &super::EntityRenderData, bb_height: f32) -> Mat4 {
    world_transform_with_setup(data, Some(bb_height))
}

fn world_transform_with_setup(data: &super::EntityRenderData, upside_down: Option<f32>) -> Mat4 {
    // `data.scale` = facteur d'âge (0.5 bébé) × échelle d'espèce (taille de
    // slime, géant 6.0). Le facteur d'âge 0.5 n'est une échelle globale que
    // pour `VillagerRenderer`/`StriderRenderer` ; pour les
    // `AgeableListModel`/`AgeableHierarchicalModel`/`renderToBuffer` bébé, il
    // est porté par les groupes du modèle (`baby::apply`) et l'échelle globale
    // du renderer reste `renderer_scale` (× échelle d'espèce).
    let baby = super::baby::is_baby(data.scale);
    let species = data.scale / if baby { 0.5 } else { 1.0 };
    let age_global = if baby {
        super::baby::renderer_baby_scale(data.model)
    } else {
        1.0
    };
    let s = species * age_global;
    let [rx, ry, rz] = data.renderer_scale;
    let yaw = Rad((180.0 - data.yaw).to_radians());
    let position = Matrix4::from_translation(cgmath::vec3(
        data.position[0],
        data.position[1],
        data.position[2],
    ));
    // `LivingEntityRenderer.render` : `T(pos) · Ry(180−yaw) · setupRotations ·
    // S(−1,−1,1) · scale(renderer) · T(0,−1,501,0)`. `T(0,−1,5)` reste à
    // droite de l'échelle : les pieds du modèle restent sur `position` quelle
    // que soit l'échelle du renderer (comme Vanilla).
    let setup = match upside_down {
        Some(bb_height) => {
            Matrix4::from_translation(cgmath::vec3(0.0, bb_height + 0.1, 0.0))
                * Matrix4::from_angle_z(Rad(std::f32::consts::PI))
        }
        None => Matrix4::identity(),
    };
    position
        * Matrix4::from_angle_y(yaw)
        * setup
        * Matrix4::from_nonuniform_scale(-s * rx, -s * ry, s * rz)
        * Matrix4::from_translation(cgmath::vec3(0.0, -24.0 / UNITS_PER_BLOCK, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::entity::{EntityRenderData, ModelKind};
    use cgmath::SquareMatrix;

    /// Enveloppe (min, max) d'une face en UV normalisés.
    fn rect(cube: &Cube, face: Face, tex: [u32; 2]) -> ([f32; 2], [f32; 2]) {
        cube.face_uv_rect(face, tex)
    }

    /// Point en unités modèle (y vers le bas) → espace des pivots (blocs).
    fn mp(x: f32, y: f32, z: f32) -> Point3<f32> {
        Point3::new(
            x / UNITS_PER_BLOCK,
            y / UNITS_PER_BLOCK,
            z / UNITS_PER_BLOCK,
        )
    }

    /// Table Vanilla complète pour un cube `texOffs(0,0)` de taille (8,8,8)
    /// (tête de zombie sur une texture 64x64) : les 6 faces tombent exactement
    /// sur les rectangles du skin (face avant au NORTH = (8,8)-(16,16)).
    #[test]
    fn uv_cube_8x8x8_texoffs_0_0() {
        let cube = Cube::new([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]);
        let tex = [64, 64];
        let px = |r: ([f32; 2], [f32; 2])| {
            [
                (r.0[0] * 64.0, r.0[1] * 64.0),
                (r.1[0] * 64.0, r.1[1] * 64.0),
            ]
        };
        // DOWN (-Y) = dessus de la tête du skin : (8,0)-(16,8).
        assert_eq!(px(rect(&cube, Face::Down, tex)), [(8.0, 0.0), (16.0, 8.0)]);
        // UP (+Y) = dessous : (16,0)-(24,8).
        assert_eq!(px(rect(&cube, Face::Up, tex)), [(16.0, 0.0), (24.0, 8.0)]);
        // WEST (-X) = côté droit : (0,8)-(8,16).
        assert_eq!(px(rect(&cube, Face::West, tex)), [(0.0, 8.0), (8.0, 16.0)]);
        // NORTH (-Z) = visage : (8,8)-(16,16).
        assert_eq!(
            px(rect(&cube, Face::North, tex)),
            [(8.0, 8.0), (16.0, 16.0)]
        );
        // EAST (+X) = côté gauche : (16,8)-(24,16).
        assert_eq!(
            px(rect(&cube, Face::East, tex)),
            [(16.0, 8.0), (24.0, 16.0)]
        );
        // SOUTH (+Z) = derrière : (24,8)-(32,16).
        assert_eq!(
            px(rect(&cube, Face::South, tex)),
            [(24.0, 8.0), (32.0, 16.0)]
        );
    }

    /// Table Vanilla pour un cube non cubique : corps de zombie
    /// `texOffs(16,16)` de taille (8,12,4) → w=8, h=12, d=4.
    #[test]
    fn uv_cube_non_cubique_corps_zombie() {
        let cube = Cube::new([16, 16], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0]);
        let tex = [64, 32];
        let px = |r: ([f32; 2], [f32; 2])| {
            [
                (r.0[0] * 64.0, r.0[1] * 32.0),
                (r.1[0] * 64.0, r.1[1] * 32.0),
            ]
        };
        assert_eq!(
            px(rect(&cube, Face::Down, tex)),
            [(20.0, 16.0), (28.0, 20.0)]
        );
        assert_eq!(px(rect(&cube, Face::Up, tex)), [(28.0, 16.0), (36.0, 20.0)]);
        assert_eq!(
            px(rect(&cube, Face::West, tex)),
            [(16.0, 20.0), (20.0, 32.0)]
        );
        assert_eq!(
            px(rect(&cube, Face::North, tex)),
            [(20.0, 20.0), (28.0, 32.0)]
        );
        assert_eq!(
            px(rect(&cube, Face::East, tex)),
            [(28.0, 20.0), (32.0, 32.0)]
        );
        assert_eq!(
            px(rect(&cube, Face::South, tex)),
            [(32.0, 20.0), (40.0, 32.0)]
        );
    }

    /// Les 4 sommets d'une face sont les 4 coins exacts de son rectangle UV
    /// (aucune face ne déborde du rectangle Vanilla).
    #[test]
    fn uv_sommets_par_face_correspondent_au_rectangle() {
        let cube = Cube::new([16, 16], [-4.0, 0.0, -2.0], [8.0, 12.0, 4.0]);
        let tex = [64, 32];
        for face in Face::ALL {
            let (min, max) = cube.face_uv_rect(face, tex);
            let verts = cube.face_vertices(face, tex);
            for (_, uv) in verts {
                assert!(
                    (uv[0] - min[0]).abs() < 1e-6 || (uv[0] - max[0]).abs() < 1e-6,
                    "u hors rectangle pour {:?}",
                    face
                );
                assert!(
                    (uv[1] - min[1]).abs() < 1e-6 || (uv[1] - max[1]).abs() < 1e-6,
                    "v hors rectangle pour {:?}",
                    face
                );
            }
        }
    }

    /// `mirror` échange les bornes x du cube (le polygone est inversé ensuite) :
    /// la face WEST d'un bras gauche mirroité se retrouve du côté opposé.
    #[test]
    fn mirror_echange_les_bornes_x() {
        let normal = Cube::new([40, 16], [-3.0, -2.0, -2.0], [4.0, 12.0, 4.0]);
        let mirrored = Cube::new([40, 16], [-3.0, -2.0, -2.0], [4.0, 12.0, 4.0]).mirrored();
        let west_x = |c: &Cube| c.face_vertices(Face::West, [64, 32])[0].0[0];
        assert!((west_x(&normal) - (-3.0)).abs() < 1e-6);
        assert!((west_x(&mirrored) - 1.0).abs() < 1e-6);
        // Le miroir ne change pas la taille du cube.
        assert_eq!(normal.size(), mirrored.size());
    }

    /// Gonflement (`CubeDeformation` 0.5 du chapeau) : géométrie étendue de 0.5
    /// par côté, rectangle UV inchangé (taille non gonflée).
    #[test]
    fn inflate_etend_la_geometrie_sans_changer_uv() {
        let hat = Cube::inflated([32, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0], 0.5);
        let verts = hat.face_vertices(Face::North, [64, 64]);
        let xs: Vec<f32> = verts.iter().map(|(p, _)| p[0]).collect();
        let ys: Vec<f32> = verts.iter().map(|(p, _)| p[1]).collect();
        assert!((xs.iter().cloned().fold(f32::INFINITY, f32::min) - (-4.5)).abs() < 1e-6);
        assert!((xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max) - 4.5).abs() < 1e-6);
        assert!((ys.iter().cloned().fold(f32::INFINITY, f32::min) - (-8.5)).abs() < 1e-6);
        assert!((ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max) - 0.5).abs() < 1e-6);
        // UV du chapeau = UV de la tête décalées de `texOffs` (32,0) → +0.5 en u
        // sur une texture 64x64 (le gonflement ne change pas le dépliage).
        let head = Cube::new([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]);
        let (h_min, h_max) = head.face_uv_rect(Face::North, [64, 64]);
        let (min, max) = hat.face_uv_rect(Face::North, [64, 64]);
        assert!((min[0] - (h_min[0] + 0.5)).abs() < 1e-6);
        assert!((min[1] - h_min[1]).abs() < 1e-6);
        assert!((max[0] - (h_max[0] + 0.5)).abs() < 1e-6);
        assert!((max[1] - h_max[1]).abs() < 1e-6);
    }

    /// Gonflement non uniforme (`CubeDeformation(0, 5.5, 0)` des pattes bébé
    /// des équidés) : seule la composante Y étend le cube, les UV restent
    /// ceux de la boîte non gonflée.
    #[test]
    fn inflate_non_uniforme_par_axe() {
        let leg = Cube::inflated_xyz([48, 21], [-1.0, -1.01, -1.0], [4.0, 11.0, 4.0], [0.0, 5.5, 0.0]);
        let verts = leg.face_vertices(Face::North, [64, 64]);
        let ys: Vec<f32> = verts.iter().map(|(p, _)| p[1]).collect();
        let xs: Vec<f32> = verts.iter().map(|(p, _)| p[0]).collect();
        assert!((ys.iter().cloned().fold(f32::INFINITY, f32::min) - (-6.51)).abs() < 1e-5);
        assert!((ys.iter().cloned().fold(f32::NEG_INFINITY, f32::max) - 15.49).abs() < 1e-5);
        assert_eq!(xs.iter().cloned().fold(f32::INFINITY, f32::min), -1.0);
        assert_eq!(xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max), 3.0);
        // `size()` et UV restent ceux de la boîte non gonflée.
        assert_eq!(leg.size(), [4.0, 11.0, 4.0]);
        let plain = Cube::new([48, 21], [-1.0, -1.01, -1.0], [4.0, 11.0, 4.0]);
        assert_eq!(leg.face_uv_rect(Face::North, [64, 64]), plain.face_uv_rect(Face::North, [64, 64]));
        assert_eq!(leg.inflate, 0.0);
        assert_eq!(leg.grow, [0.0, 5.5, 0.0]);
    }

    /// Hiérarchie parent → enfant : la rotation du parent s'applique au pivot de
    /// l'enfant (pivot (4,0,0) sous un parent tourné de 90° autour de Y).
    #[test]
    fn hierarchie_rotation_du_parent() {
        let parent = ModelPart::new([0.0, 0.0, 0.0]).rotated([0.0, 90.0, 0.0]);
        let child = ModelPart::new([4.0, 0.0, 0.0]);
        let parent_m = parent.local_transform(Matrix4::identity());
        let child_m = child.local_transform(parent_m);
        let p = child_m.transform_point(Point3::new(0.0, 0.0, 0.0));
        // Ry(90°) : (x, z) → (x·cos + z·sin, −x·sin + z·cos) → (0, −0.25).
        assert!((p.x - 0.0).abs() < 1e-6, "x = {}", p.x);
        assert!((p.y - 0.0).abs() < 1e-6);
        assert!((p.z - (-0.25)).abs() < 1e-6, "z = {}", p.z);
    }

    /// La rotation propre de l'enfant se compose après celle du parent.
    #[test]
    fn hierarchie_rotation_composee() {
        let parent = ModelPart::new([0.0, 0.0, 0.0]).rotated([0.0, 90.0, 0.0]);
        let child = ModelPart::new([0.0, 0.0, 0.0]).rotated([0.0, 90.0, 0.0]);
        let m = child.local_transform(parent.local_transform(Matrix4::identity()));
        let p = m.transform_point(Point3::new(1.0, 0.0, 0.0));
        // Ry(180°) : (1,0,0) → (−1,0,0).
        assert!((p.x - (-1.0)).abs() < 1e-6, "x = {}", p.x);
        assert!((p.z - 0.0).abs() < 1e-6);
    }

    /// `y` vers le bas comme Vanilla : un pivot à `y = −4` (unités modèle) est
    /// **au-dessus** de l'origine après la transformation monde.
    #[test]
    fn y_vers_le_bas_pivot_negatif_au_dessus() {
        let data = EntityRenderData {
               renderer_scale: [1.0; 3],
            model: ModelKind::Zombie,
            position: [0.0, 0.0, 0.0],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        };
        let m = world_transform(&data);
        // `y` modèle vers le bas : un point à `y = −4` (4 unités au-dessus du
        // niveau de la tête) est **plus haut** qu'un point à `y = +4`.
        // Le niveau de la tête (`y = 0`) est à 1.5 bloc au-dessus des pieds.
        let haut = m.transform_point(mp(0.0, -4.0, 0.0));
        let bas = m.transform_point(mp(0.0, 4.0, 0.0));
        assert!(haut.y > bas.y, "haut {} > bas {}", haut.y, bas.y);
        assert!((haut.y - 1.75).abs() < 1e-6, "y = {}", haut.y);
        assert!((bas.y - 1.25).abs() < 1e-6, "y = {}", bas.y);
        // Pieds du modèle (y = 24) : exactement sur la position de l'entité.
        let feet = m.transform_point(mp(0.0, 24.0, 0.0));
        assert!(feet.y.abs() < 1e-6, "y des pieds = {}", feet.y);
        // Sommet du crâne (y = −8) : 2 blocs au-dessus.
        let top = m.transform_point(mp(0.0, -8.0, 0.0));
        assert!((top.y - 2.0).abs() < 1e-6, "y du crâne = {}", top.y);
    }

    /// La transformation monde place l'avant du modèle (−Z local, face NORTH)
    /// vers l'avant de l'entité : yaw 0 → +Z, yaw 90° → −X (comme Vanilla).
    #[test]
    fn orientation_yaw_vanilla() {
        let base = EntityRenderData {
               renderer_scale: [1.0; 3],
            model: ModelKind::Zombie,
            position: [10.0, 64.0, -3.0],
            yaw: 0.0,
            head_yaw: 0.0,
            head_pitch: 0.0,
            limb_swing: 0.0,
            limb_swing_amount: 0.0,
            scale: 1.0,
        };
        // Avant du modèle : z = −4 unités (le visage est sur la face NORTH).
        let front = world_transform(&base).transform_point(mp(0.0, 0.0, -4.0));
        assert!(front.z > base.position[2], "yaw 0 doit regarder +Z");
        assert!((front.x - base.position[0]).abs() < 1e-6);

        let west = world_transform(&EntityRenderData { yaw: 90.0, ..base })
            .transform_point(mp(0.0, 0.0, -4.0));
        assert!(west.x < base.position[0], "yaw 90 doit regarder −X");
        assert!((west.z - base.position[2]).abs() < 1e-6);

        // Bébé `AgeableListModel` (zombie) : l'échelle 0.5 n'est pas globale
        // (`HumanoidModel` applique tête 0.75 / corps 0.5 par groupes dans
        // `renderToBuffer`) : `world_transform` est identique à l'adulte,
        // pieds sur la position.
        let baby = world_transform(&EntityRenderData { scale: 0.5, ..base });
        let top = baby.transform_point(mp(0.0, -8.0, 0.0));
        assert!(
            (top.y - (base.position[1] + 2.0)).abs() < 1e-6,
            "y = {}",
            top.y
        );
        let feet = baby.transform_point(mp(0.0, 24.0, 0.0));
        assert!((feet.y - base.position[1]).abs() < 1e-6);

        // `VillagerRenderer.scale` : `0.9375 × 0.5` pour un bébé, bien une
        // échelle globale (VillagerModel n'a pas de groupe bébé) ; les pieds
        // restent sur `position` car `T(0, -1.5)` est à droite de l'échelle.
        let villager_baby = world_transform(&EntityRenderData {
            model: ModelKind::Villager,
            scale: 0.5,
            renderer_scale: [0.9375; 3],
            ..base
        });
        let top = villager_baby.transform_point(mp(0.0, -8.0, 0.0));
        assert!(
            (top.y - (base.position[1] + 2.0 * 0.5 * 0.9375)).abs() < 1e-6,
            "y = {}",
            top.y
        );
        let feet = villager_baby.transform_point(mp(0.0, 24.0, 0.0));
        assert!((feet.y - base.position[1]).abs() < 1e-6);
    }

    /// Un cube plein émet 24 sommets et 36 indices (6 faces × 4 sommets).
    #[test]
    fn cube_emet_24_sommets_36_indices() {
        let model =
            ModelPart::new([0.0, 0.0, 0.0]).add_box([0, 0], [-4.0, -8.0, -4.0], [8.0, 8.0, 8.0]);
        let (v, i) = model_vertices(&model, [64, 64], Matrix4::identity(), &|_, base| base);
        assert_eq!(v.len(), 24);
        assert_eq!(i.len(), 36);
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
        assert_eq!(&i[..6], &[0, 1, 2, 0, 2, 3]);
    }

    /// `texOffs` signé : la membrane d'aile du dragon (`texOffs(-56, 88)`)
    /// échantillonne `[0, 56]` et non `[56, 112]` (face visible), et une
    /// nageoire à UV négatifs (`texOffs(-4, 0)`, face Down `[-2, 0]`) est
    /// bouclée en `[30, 32]` texels comme `GL_REPEAT`.
    #[test]
    fn tex_offs_signe_et_bouclage_uv() {
        let wing_skin = Cube::new([-56, 88], [-56.0, 0.0, 2.0], [56.0, 0.0, 56.0]);
        assert_eq!(wing_skin.tex_offs, [-56, 88]);
        let (min, max) = wing_skin.face_uv_rect(Face::Down, [256, 256]);
        assert!((min[0] - 0.0).abs() < 1e-6, "u0 = {}", min[0]);
        assert!((max[0] - 56.0 / 256.0).abs() < 1e-6, "u1 = {}", max[0]);
        assert!((min[1] - 88.0 / 256.0).abs() < 1e-6);
        assert!((max[1] - 144.0 / 256.0).abs() < 1e-6);

        let fin = Cube::new([-4, 0], [-2.0, 0.0, 0.0], [2.0, 0.0, 2.0]);
        let (min, max) = fin.face_uv_rect(Face::Down, [32, 32]);
        assert!((min[0] - 30.0 / 32.0).abs() < 1e-6, "u0 = {}", min[0]);
        assert!((max[0] - 1.0).abs() < 1e-6, "u1 = {}", max[0]);
        assert!((min[1] - 0.0).abs() < 1e-6);
        assert!((max[1] - 2.0 / 32.0).abs() < 1e-6);
        let verts = fin.face_vertices(Face::Down, [32, 32]);
        let us: Vec<f32> = verts.iter().map(|(_, uv)| uv[0]).collect();
        assert!(us.iter().all(|u| (0.0..=1.0).contains(u)));
        assert!(us.iter().any(|u| (*u - 30.0 / 32.0).abs() < 1e-6));
        assert!(us.iter().any(|u| (*u - 1.0).abs() < 1e-6));
    }
}
