//! What there can be in a world's picture: the kinds of place, what's built
//! there, and the blocks both are drawn in. The colours are our own.

/// How a block is drawn, and what counts as one thing with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    Ground,
    Grass,
    Trunk,
    Leaf,
    Wall,
    Roof,
    /// Shines at night.
    Glow,
    Window,
    Door,
    Water,
    // Things too thin to be a block.
    Tuft,
    Flower,
    Mushroom,
    Post,
    Reed,
    Vine,
    Banner,
    Lamp,
    Fire,
    Torch,
    /// One of the End's lights: a thin white rod.
    Rod,
    /// What heals the dragon, in its glass.
    Crystal,
    Egg,
    /// Glass with a light in it.
    Beacon,
    /// A row of bars, lying flat.
    Cage,
}

impl Form {
    pub fn is_small(self) -> bool {
        self as u8 >= Form::Tuft as u8
    }

    pub fn is_ground(self) -> bool {
        matches!(self, Form::Ground | Form::Grass)
    }

    pub fn is_lit(self) -> bool {
        matches!(
            self,
            Form::Glow
                | Form::Window
                | Form::Lamp
                | Form::Fire
                | Form::Torch
                | Form::Rod
                | Form::Crystal
                | Form::Beacon
        )
    }
}

macro_rules! blocks {
    ($($name:ident $colour:literal $form:ident)*) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub(crate) enum Block { #[default] Air, $($name),* }

        impl Block {
            pub fn colour(self) -> u32 {
                match self { Block::Air => 0, $(Block::$name => $colour),* }
            }

            pub fn form(self) -> Form {
                match self { Block::Air => Form::Tuft, $(Block::$name => Form::$form),* }
            }
        }
    };
}

blocks! {
    Grass 0x63b548 Grass  Lush 0x46a83c Grass  Dry 0xc9b04a Grass  Blossom 0x8fce62 Grass
    Mycelium 0xa889b8 Grass  Snowy 0xf1f7ff Grass  Boggy 0x6f8f3c Grass  Pale 0xb4bcb0 Grass
    Podzol 0x8a6a35 Grass  Crimson 0xd3303f Grass  Warped 0x1fae9b Grass  Moss 0x6f9f3a Grass
    Dirt 0x8a5d3e Ground  Stone 0x8a8d99 Ground  Deep 0x575a6b Ground  Sand 0xf2d58d Ground
    Sandstone 0xd9b36b Ground  RedSand 0xdd7a3a Ground  Terracotta 0xb9552f Ground
    PaleClay 0xe6b07c Ground  DarkClay 0x8d3f33 Ground  Snow 0xf6faff Ground  Ice 0x9fd6ff Ground
    Gravel 0x9a938f Ground  Netherrack 0x7d2a30 Ground  Basalt 0x4b4a57 Ground
    SoulSand 0x5a4436 Ground  EndStone 0xeeeeb4 Ground  Amethyst 0xa06be0 Ground
    Sculk 0x125163 Ground  Dripstone 0x9a7560 Ground  Sulfur 0xd8c94a Ground  Mud 0x5a4a44 Ground
    Calcite 0xe4e4de Ground
    Oak 0x7a5634 Trunk  Birch 0xe9e6da Trunk  Spruce 0x5a3d28 Trunk  Cherry 0x6b3a48 Trunk
    DarkOak 0x46301f Trunk  Jungle 0x8a6236 Trunk  Acacia 0x9a6a52 Trunk  Mangrove 0x7a3a34 Trunk
    Stem 0xefe4d2 Trunk  RedStem 0x8a2f52 Trunk  BlueStem 0x2f7f86 Trunk  Bamboo 0x7fbf3f Trunk
    Chorus 0xa878c8 Trunk  Bone 0xe9e2c8 Trunk
    OakLeaf 0x4c9a3c Leaf  BirchLeaf 0x8dbb4a Leaf  SpruceLeaf 0x33735a Leaf
    CherryLeaf 0xf59ac4 Leaf  DarkLeaf 0x2f6f33 Leaf  JungleLeaf 0x2f9c3a Leaf
    AcaciaLeaf 0x8fae38 Leaf  MangroveLeaf 0x5aa23a Leaf  PaleLeaf 0xc3c9c4 Leaf
    AutumnLeaf 0xef8a32 Leaf  GoldLeaf 0xf2b83a Leaf  RedWart 0xc4283a Leaf  BlueWart 0x19a596 Leaf
    Cactus 0x55a04a Leaf  RedCap 0xd9342f Leaf  BrownCap 0xa97650 Leaf  ChorusFlower 0xefd2f7 Leaf
    Kelp 0x3f8f5a Leaf  PinkCoral 0xff6fa5 Leaf  BlueCoral 0x5a7cf0 Leaf  YellowCoral 0xffc63f Leaf
    Plank 0xc09352 Wall  DarkPlank 0x6f4e30 Wall  SprucePlank 0x8a6238 Wall
    AcaciaPlank 0xcf6f3c Wall  MangrovePlank 0xa83f38 Wall
    JunglePlank 0xc08a5c Wall  Plaster 0xf3eadb Wall  Cobble 0x8d8f97 Wall  StoneBrick 0x8f929c Wall
    MossBrick 0x79906a Wall  SandBrick 0xe6c780 Wall  Orange 0xe07a2c Wall  BlueTile 0x3f6ea5 Wall
    Obsidian 0x2a1a45 Wall  Prism 0x8fe0c4 Wall  DarkPrism 0x4fa088 Wall  NetherBrick 0x4a1c28 Wall
    Blackstone 0x35323f Wall  Purpur 0xb98abb Wall  EndBrick 0xe8ecb0 Wall  Gold 0xffd23f Wall
    Clay 0xb5654a Wall  Hay 0xe2b93c Wall  Copper 0xd07a4f Wall  Aged 0x5aa88c Wall  Tuff 0x6f756c Wall
    Books 0xa8653c Wall  Iron 0xe2e2e4 Wall  Emerald 0x3fcb68 Wall  Diamond 0x62ddd6 Wall
    Netherite 0x4a444c Wall  Beacon 0x8ff5ee Beacon  Magenta 0xb04ad8 Wall  MudBrick 0x8f6c52 Wall  Gilded 0x6a5632 Wall
    DeepBrick 0x4d5163 Wall  Reinforced 0x5f7077 Wall  DeepTile 0x34374a Roof  Bedrock 0x5c5c66 Wall
    Chest 0xb87a32 Wall  Prismarine 0x9fe0cf Glow  Crying 0x4c1f8c Glow  Bulb 0xffc46a Glow
    Spawner 0x3a4258 Wall  Vault 0x5ad8e8 Glow  Sensor 0x35d8e0 Glow  Jack 0xf0902a Glow
    EyeFrame 0x7fae7a Wall
    BlueRoof 0x3f6ea5 Roof  DarkRoof 0x553a26 Roof  GreenRoof 0x3f7f6a Roof
    PinkRoof 0xd97fa6 Roof  SnowRoof 0xeef5ff Roof  GoldRoof 0xd9ab3a Roof
    OakRoof 0xa67c42 Roof  AcaciaRoof 0xc65f30 Roof
    Canvas 0xeceef0 Roof
    Glass 0xffd884 Window  Door 0x5b3a22 Door  Dark 0x1c1824 Door
    EndPortal 0x1b6f78 Glow  Lava 0xff8a24 Glow  Magma 0xe0602a Glow
    Crystal 0xf07ae0 Crystal  Torch 0xffcf5a Torch  Rod 0xfff0e2 Rod  Egg 0x1c1026 Egg  Shroomlight 0xffb45a Glow
    Water 0x3f9be0 Water
    Blade 0x5fae45 Tuft  DryBlade 0xcdb24c Tuft  Crop 0x7fc24a Tuft  Wheat 0xe6c145 Tuft
    Bush 0xb58a4a Tuft  RedRoot 0xff5060 Tuft  BlueRoot 0x2fd8c4 Tuft  Fern 0x4f8f5a Tuft
    Poppy 0xff5a5a Flower  Dandelion 0xffd83f Flower  Cornflower 0x6aa8ff Flower
    Daisy 0xffffff Flower  Petal 0xff9ad0 Flower  Allium 0xb87aff Flower
    RedShroom 0xe0342e Mushroom  BrownShroom 0xb98a62 Mushroom
    Cobweb 0xe4e8ee Tuft  Bars 0x7d8290 Post  Cage 0x7d8290 Cage  Fence 0x8a6238 Post
    Cane 0x8fcf5a Reed  Sunflower 0xffcf2f Reed  HangingVine 0x4f9a3a Vine  Kelpling 0x3f9f6a Reed
    Flag 0xd8dce8 Banner  Lantern 0xffcf6a Lamp  SoulLantern 0x6fe6f0 Lamp
    Flame 0xff9a34 Fire  SoulFlame 0x4fd8e8 Fire
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tree {
    Oak,
    Birch,
    TallBirch,
    Spruce,
    Giant,
    Cherry,
    Dark,
    Pale,
    Jungle,
    BambooStand,
    Acacia,
    Mangrove,
    Swamp,
    Autumn,
    RedCap,
    BrownCap,
    Cactus,
    Spike,
    Spire,
    Crimson,
    Warped,
    Column,
    Chorus,
    Azalea,
    Crystals,
    Drip,
    Kelp,
    Coral,
    Boulder,
    Iceberg,
    Bones,
}

/// The dimension, near enough: what's over it all, and under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Realm {
    Open,
    /// Under the ground.
    Under,
    Nether,
    End,
}

/// What a village's houses are made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Oak,
    Dark,
    Spruce,
    Snowy,
    Cherry,
    Jungle,
    Acacia,
    Desert,
    Mangrove,
}

macro_rules! places {
    ($($name:ident)*) => {
        /// A kind of place.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Place { $($name),* }
        impl Place {
            pub const ALL: &[Place] = &[$(Place::$name),*];
        }
    };
}

places! {
    Plains SunflowerPlains Forest Dappled FlowerForest Birch TallBirch Dark Pale Taiga GiantTaiga
    SnowyTaiga SnowyPlains IceSpikes Grove SnowyPeaks StonyPeaks Windswept WindsweptForest Meadow
    Cherry Jungle SparseJungle BambooJungle Savanna Plateau Desert Badlands ErodedBadlands
    WoodedBadlands Swamp Mangrove Mushroom Beach SnowyBeach StonyShore River FrozenRiver Ocean
    ColdOcean FrozenOcean WarmOcean Caves LushCaves Dripstone IceCaves SulfurCaves DeepDark Wastes
    Crimson Warped SoulValley Basalt DragonIsle EndHighlands EndBarrens Void
}

pub(crate) struct Land {
    pub top: Block,
    pub under: Block,
    pub rock: Block,
    /// Which trees, and how likely each is where there's room, of 100.
    pub trees: &'static [(Tree, u32)],
    pub small: &'static [Block],
    pub look: Look,
}

impl Place {
    /// The place a biome is, by its name without what it's from. One a mod
    /// brings goes by the words in its name.
    pub fn of(biome: &str) -> Place {
        use Place::*;
        match biome {
            "plains" => Plains,
            "sunflower_plains" => SunflowerPlains,
            "forest" => Forest,
            "dappled_forest" => Dappled,
            "flower_forest" => FlowerForest,
            "birch_forest" => Birch,
            "old_growth_birch_forest" => TallBirch,
            "dark_forest" => Dark,
            "pale_garden" => Pale,
            "taiga" => Taiga,
            "old_growth_pine_taiga" | "old_growth_spruce_taiga" => GiantTaiga,
            "snowy_taiga" => SnowyTaiga,
            "snowy_plains" => SnowyPlains,
            "ice_spikes" => IceSpikes,
            "grove" => Grove,
            "snowy_slopes" | "frozen_peaks" | "jagged_peaks" => SnowyPeaks,
            "stony_peaks" => StonyPeaks,
            "windswept_hills" | "windswept_gravelly_hills" => Windswept,
            "windswept_forest" => WindsweptForest,
            "meadow" => Meadow,
            "cherry_grove" => Cherry,
            "jungle" => Jungle,
            "sparse_jungle" => SparseJungle,
            "bamboo_jungle" => BambooJungle,
            "savanna" => Savanna,
            "savanna_plateau" | "windswept_savanna" => Plateau,
            "desert" => Desert,
            "badlands" => Badlands,
            "eroded_badlands" => ErodedBadlands,
            "wooded_badlands" => WoodedBadlands,
            "swamp" => Swamp,
            "mangrove_swamp" => Mangrove,
            "mushroom_fields" => Mushroom,
            "beach" => Beach,
            "snowy_beach" => SnowyBeach,
            "stony_shore" => StonyShore,
            "river" => River,
            "frozen_river" => FrozenRiver,
            "ocean" | "deep_ocean" => Ocean,
            "cold_ocean" | "deep_cold_ocean" => ColdOcean,
            "frozen_ocean" | "deep_frozen_ocean" => FrozenOcean,
            "warm_ocean" | "lukewarm_ocean" | "deep_lukewarm_ocean" => WarmOcean,
            "lush_caves" => LushCaves,
            "dripstone_caves" => Dripstone,
            "ice_caves" => IceCaves,
            "sulfur_caves" => SulfurCaves,
            "deep_dark" => DeepDark,
            "nether_wastes" => Wastes,
            "crimson_forest" => Crimson,
            "warped_forest" => Warped,
            "soul_sand_valley" => SoulValley,
            "basalt_deltas" => Basalt,
            "the_end" => DragonIsle,
            "end_highlands" | "end_midlands" => EndHighlands,
            "end_barrens" | "small_end_islands" => EndBarrens,
            "the_void" => Void,
            _ => Place::by_words(biome, false),
        }
    }

    /// The same where it's known whether it's in the Overworld: a mod's basalt
    /// cliffs there aren't the Nether's.
    pub fn among(biome: &str, open: bool) -> Place {
        match Place::of(biome) {
            place if open && matches!(place.realm(), Realm::Nether | Realm::End) => {
                Place::by_words(biome, true)
            }
            place => place,
        }
    }

    fn by_words(biome: &str, open: bool) -> Place {
        use Place::*;
        const WORDS: &[(&str, Place)] = &[
            ("crimson", Crimson),
            ("warped", Warped),
            ("nether", Wastes),
            ("basalt", Basalt),
            ("soul", SoulValley),
            ("end", EndHighlands),
            ("deep_dark", DeepDark),
            ("cave", Caves),
            ("cavern", Caves),
            ("frozen_ocean", FrozenOcean),
            ("warm_ocean", WarmOcean),
            ("reef", WarmOcean),
            ("ocean", Ocean),
            ("sea", Ocean),
            ("river", River),
            ("lake", River),
            ("mushroom", Mushroom),
            ("fung", Mushroom),
            ("cherry", Cherry),
            ("blossom", Cherry),
            ("sakura", Cherry),
            ("mangrove", Mangrove),
            ("swamp", Swamp),
            ("bog", Swamp),
            ("marsh", Swamp),
            ("wetland", Swamp),
            ("bamboo", BambooJungle),
            ("jungle", Jungle),
            ("tropic", Jungle),
            ("rainforest", Jungle),
            ("savanna", Savanna),
            ("shrubland", Savanna),
            ("outback", Savanna),
            ("badlands", Badlands),
            ("mesa", Badlands),
            ("canyon", Badlands),
            ("desert", Desert),
            ("dune", Desert),
            ("oasis", Desert),
            ("snowy_taiga", SnowyTaiga),
            ("peak", SnowyPeaks),
            ("glacier", SnowyPeaks),
            ("alp", SnowyPeaks),
            ("snow", SnowyPlains),
            ("ice", SnowyPlains),
            ("frozen", SnowyPlains),
            ("tundra", SnowyPlains),
            ("maple", Dappled),
            ("autumn", Dappled),
            ("fall", Dappled),
            ("redwood", GiantTaiga),
            ("taiga", Taiga),
            ("conifer", Taiga),
            ("pine", Taiga),
            ("spruce", Taiga),
            ("birch", Birch),
            ("dark", Dark),
            ("lavender", FlowerForest),
            ("flower", FlowerForest),
            ("meadow", Meadow),
            ("mountain", Windswept),
            ("hill", Windswept),
            ("cliff", StonyPeaks),
            ("beach", Beach),
            ("shore", Beach),
            ("wood", Forest),
            ("forest", Forest),
            ("grove", Forest),
        ];
        // Short ones are in many others: "seasonal", "legend", "spice".
        let is_in = |word: &str| {
            let mut words = biome.split('_');
            match word {
                "sea" | "end" | "ice" | "bog" | "fall" => {
                    words.any(|it| it == word || it.strip_suffix('s') == Some(word))
                }
                "soul" | "alp" | "lake" | "pine" | "hill" | "dune" => {
                    words.any(|it| it.starts_with(word))
                }
                _ => biome.contains(word),
            }
        };
        let elsewhere = |place: Place| matches!(place.realm(), Realm::Nether | Realm::End);
        let mut words = WORDS
            .iter()
            .filter(|(_, place)| !(open && elsewhere(*place)));
        let known = words.find(|(word, _)| is_in(word));
        known.map_or(Plains, |(_, place)| *place)
    }

    /// Water for the most part.
    pub fn is_sea(self) -> bool {
        use Place::*;
        matches!(self, Ocean | ColdOcean | FrozenOcean | WarmOcean)
    }

    pub fn is_river(self) -> bool {
        matches!(self, Place::River | Place::FrozenRiver)
    }

    pub fn is_shore(self) -> bool {
        matches!(self, Place::Beach | Place::SnowyBeach | Place::StonyShore)
    }

    pub fn is_under(self) -> bool {
        use Place::*;
        matches!(
            self,
            Caves | LushCaves | Dripstone | IceCaves | SulfurCaves | DeepDark
        )
    }

    pub fn realm(self) -> Realm {
        use Place::*;
        match self {
            Wastes | Crimson | Warped | SoulValley | Basalt => Realm::Nether,
            DragonIsle | EndHighlands | EndBarrens | Void => Realm::End,
            place if place.is_under() => Realm::Under,
            _ => Realm::Open,
        }
    }

    /// Its precipitation is snow.
    pub fn is_snowy(self) -> bool {
        use Place::*;
        matches!(
            self,
            SnowyTaiga
                | SnowyPlains
                | IceSpikes
                | Grove
                | SnowyPeaks
                | SnowyBeach
                | FrozenRiver
                | FrozenOcean
        )
    }

    /// It neither rains nor snows there.
    pub fn is_dry(self) -> bool {
        use Place::*;
        matches!(
            self,
            Desert | Savanna | Plateau | Badlands | ErodedBadlands | WoodedBadlands
        )
    }

    /// How steep it is: 1 for most.
    pub(crate) fn steep(self) -> f32 {
        use Place::*;
        match self {
            SnowyPeaks | StonyPeaks => 2.2,
            ErodedBadlands | Windswept | WindsweptForest | Plateau => 1.7,
            Grove | Meadow | Cherry | Badlands | WoodedBadlands => 1.35,
            Swamp | Mangrove | Beach | SnowyBeach => 0.45,
            _ => 1.,
        }
    }

    pub(crate) fn land(self) -> Land {
        use Block as B;
        use Place::*;
        use Tree as T;
        type Trees = &'static [(Tree, u32)];
        type Small = &'static [Block];
        let (top, under, rock, trees, small, look): (B, B, B, Trees, Small, Look) = match self {
            Plains | River | Void => (
                B::Grass,
                B::Dirt,
                B::Stone,
                &[(T::Oak, 28), (T::Oak, 18), (T::Birch, 8)],
                &[B::Blade, B::Blade, B::Dandelion, B::Poppy, B::Daisy],
                Look::Oak,
            ),
            SunflowerPlains => (
                B::Grass,
                B::Dirt,
                B::Stone,
                &[(T::Oak, 18)],
                &[B::Sunflower, B::Sunflower, B::Blade, B::Sunflower],
                Look::Oak,
            ),
            Forest => (
                B::Grass,
                B::Dirt,
                B::Stone,
                &[(T::Oak, 85), (T::Birch, 60)],
                &[B::Blade, B::Poppy, B::RedShroom],
                Look::Oak,
            ),
            Dappled => (
                B::Grass,
                B::Dirt,
                B::Stone,
                &[(T::Autumn, 90), (T::Autumn, 80), (T::Birch, 40)],
                &[B::Blade, B::Dandelion, B::BrownShroom],
                Look::Oak,
            ),
            FlowerForest => (
                B::Grass,
                B::Dirt,
                B::Stone,
                &[(T::Oak, 38), (T::Birch, 38)],
                &[
                    B::Poppy,
                    B::Dandelion,
                    B::Cornflower,
                    B::Daisy,
                    B::Petal,
                    B::Allium,
                ],
                Look::Oak,
            ),
            Birch => (
                B::Grass,
                B::Dirt,
                B::Stone,
                &[(T::Birch, 85)],
                &[B::Blade, B::Daisy, B::Dandelion],
                Look::Oak,
            ),
            TallBirch => (
                B::Grass,
                B::Dirt,
                B::Stone,
                &[(T::TallBirch, 95)],
                &[B::Blade, B::Daisy, B::Petal],
                Look::Oak,
            ),
            Dark => (
                B::Lush,
                B::Dirt,
                B::Stone,
                &[(T::Dark, 100), (T::Dark, 100), (T::RedCap, 45)],
                &[B::RedShroom, B::BrownShroom, B::Blade],
                Look::Dark,
            ),
            Pale => (
                B::Pale,
                B::Dirt,
                B::Stone,
                &[(T::Pale, 95)],
                &[B::Fern, B::Daisy],
                Look::Dark,
            ),
            Taiga => (
                B::Grass,
                B::Dirt,
                B::Stone,
                &[(T::Spruce, 95)],
                &[B::Fern, B::Bush, B::BrownShroom],
                Look::Spruce,
            ),
            GiantTaiga => (
                B::Podzol,
                B::Dirt,
                B::Stone,
                &[(T::Giant, 95), (T::Giant, 90), (T::Boulder, 50)],
                &[B::Fern, B::BrownShroom, B::Fern],
                Look::Spruce,
            ),
            SnowyTaiga | Grove => (
                B::Snowy,
                B::Dirt,
                B::Stone,
                &[(T::Spruce, 90)],
                &[],
                Look::Snowy,
            ),
            SnowyPlains | FrozenRiver => (
                B::Snowy,
                B::Dirt,
                B::Stone,
                &[(T::Spruce, 32)],
                &[],
                Look::Snowy,
            ),
            IceSpikes => (
                B::Snow,
                B::Ice,
                B::Stone,
                &[(T::Spike, 85)],
                &[],
                Look::Snowy,
            ),
            SnowyPeaks => (
                B::Snow,
                B::Stone,
                B::Stone,
                &[(T::Spruce, 15)],
                &[],
                Look::Snowy,
            ),
            StonyPeaks => (
                B::Stone,
                B::Calcite,
                B::Stone,
                &[(T::Boulder, 20)],
                &[],
                Look::Spruce,
            ),
            StonyShore => (
                B::Stone,
                B::Stone,
                B::Stone,
                &[(T::Boulder, 45)],
                &[],
                Look::Spruce,
            ),
            Windswept => (
                B::Grass,
                B::Stone,
                B::Stone,
                &[(T::Spruce, 22), (T::Boulder, 25)],
                &[B::Blade],
                Look::Spruce,
            ),
            WindsweptForest => (
                B::Grass,
                B::Stone,
                B::Stone,
                &[(T::Spruce, 80), (T::Oak, 40)],
                &[B::Blade, B::Fern],
                Look::Spruce,
            ),
            Meadow => (
                B::Grass,
                B::Dirt,
                B::Stone,
                &[(T::Oak, 10)],
                &[B::Cornflower, B::Daisy, B::Blade, B::Dandelion, B::Allium],
                Look::Oak,
            ),
            Cherry => (
                B::Blossom,
                B::Dirt,
                B::Stone,
                &[(T::Cherry, 90)],
                &[B::Petal, B::Petal, B::Blade],
                Look::Cherry,
            ),
            Jungle => (
                B::Lush,
                B::Dirt,
                B::Stone,
                &[(T::Jungle, 90), (T::BambooStand, 40)],
                &[B::Blade, B::Fern, B::Poppy],
                Look::Jungle,
            ),
            SparseJungle => (
                B::Lush,
                B::Dirt,
                B::Stone,
                &[(T::Jungle, 32)],
                &[B::Blade, B::Fern, B::Dandelion],
                Look::Jungle,
            ),
            BambooJungle => (
                B::Lush,
                B::Dirt,
                B::Stone,
                &[(T::BambooStand, 100), (T::BambooStand, 95), (T::Jungle, 60)],
                &[B::Blade, B::Fern],
                Look::Jungle,
            ),
            Savanna | Plateau => (
                B::Dry,
                B::Dirt,
                B::Stone,
                &[(T::Acacia, 55)],
                &[B::DryBlade, B::DryBlade],
                Look::Acacia,
            ),
            Desert => (
                B::Sand,
                B::Sandstone,
                B::Stone,
                &[(T::Cactus, 48)],
                &[B::Bush],
                Look::Desert,
            ),
            Badlands => (
                B::RedSand,
                B::Terracotta,
                B::Stone,
                &[(T::Cactus, 25)],
                &[B::Bush],
                Look::Acacia,
            ),
            ErodedBadlands => (
                B::RedSand,
                B::Terracotta,
                B::Stone,
                &[(T::Spire, 80), (T::Cactus, 20)],
                &[B::Bush],
                Look::Acacia,
            ),
            WoodedBadlands => (
                B::Dry,
                B::Terracotta,
                B::Stone,
                &[(T::Oak, 60)],
                &[B::DryBlade, B::Bush],
                Look::Acacia,
            ),
            Swamp => (
                B::Boggy,
                B::Mud,
                B::Stone,
                &[(T::Swamp, 70)],
                &[B::BrownShroom, B::Blade, B::Cane, B::Cornflower],
                Look::Dark,
            ),
            Mangrove => (
                B::Mud,
                B::Mud,
                B::Stone,
                &[(T::Mangrove, 92)],
                &[B::Blade, B::Fern],
                Look::Mangrove,
            ),
            Mushroom => (
                B::Mycelium,
                B::Dirt,
                B::Stone,
                &[(T::RedCap, 55), (T::BrownCap, 48)],
                &[B::RedShroom, B::BrownShroom],
                Look::Oak,
            ),
            Beach => (B::Sand, B::Sand, B::Stone, &[], &[B::Cane], Look::Oak),
            SnowyBeach => (B::Snow, B::Sand, B::Stone, &[], &[], Look::Snowy),
            Ocean => (
                B::Gravel,
                B::Gravel,
                B::Stone,
                &[(T::Kelp, 70)],
                &[B::Kelpling],
                Look::Oak,
            ),
            ColdOcean => (
                B::Gravel,
                B::Gravel,
                B::Stone,
                &[(T::Kelp, 85)],
                &[B::Kelpling],
                Look::Spruce,
            ),
            FrozenOcean => (
                B::Gravel,
                B::Gravel,
                B::Stone,
                &[(T::Iceberg, 60)],
                &[],
                Look::Snowy,
            ),
            WarmOcean => (
                B::Sand,
                B::Sand,
                B::Stone,
                &[(T::Coral, 95), (T::Coral, 90)],
                &[B::Kelpling],
                Look::Oak,
            ),
            Caves => (
                B::Stone,
                B::Stone,
                B::Deep,
                &[(T::Drip, 18), (T::Crystals, 8)],
                &[],
                Look::Oak,
            ),
            LushCaves => (
                B::Moss,
                B::Dirt,
                B::Stone,
                &[(T::Azalea, 45)],
                &[B::Petal, B::Blade, B::Dandelion],
                Look::Oak,
            ),
            Dripstone => (
                B::Dripstone,
                B::Dripstone,
                B::Deep,
                &[(T::Drip, 90)],
                &[],
                Look::Oak,
            ),
            IceCaves => (B::Ice, B::Ice, B::Deep, &[(T::Spike, 55)], &[], Look::Snowy),
            SulfurCaves => (
                B::Sulfur,
                B::Gravel,
                B::Deep,
                &[(T::Drip, 40)],
                &[],
                Look::Oak,
            ),
            DeepDark => (B::Sculk, B::Deep, B::Deep, &[], &[], Look::Dark),
            Wastes => (
                B::Netherrack,
                B::Netherrack,
                B::Netherrack,
                &[(T::Boulder, 15)],
                &[B::Flame],
                Look::Oak,
            ),
            Crimson => (
                B::Crimson,
                B::Netherrack,
                B::Netherrack,
                &[(T::Crimson, 90)],
                &[B::RedRoot, B::RedRoot],
                Look::Oak,
            ),
            Warped => (
                B::Warped,
                B::Netherrack,
                B::Netherrack,
                &[(T::Warped, 90)],
                &[B::BlueRoot, B::BlueRoot],
                Look::Oak,
            ),
            SoulValley => (
                B::SoulSand,
                B::SoulSand,
                B::Netherrack,
                &[(T::Bones, 35), (T::Column, 25)],
                &[B::SoulFlame],
                Look::Oak,
            ),
            Basalt => (
                B::Basalt,
                B::Basalt,
                B::Basalt,
                &[(T::Column, 75)],
                &[],
                Look::Oak,
            ),
            DragonIsle => (B::EndStone, B::EndStone, B::EndStone, &[], &[], Look::Oak),
            EndHighlands => (
                B::EndStone,
                B::EndStone,
                B::EndStone,
                &[(T::Chorus, 60)],
                &[],
                Look::Oak,
            ),
            EndBarrens => (B::EndStone, B::EndStone, B::EndStone, &[], &[], Look::Oak),
        };
        Land {
            top,
            under,
            rock,
            trees,
            small,
            look,
        }
    }
}

/// Something built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    Village(Look),
    /// Where the player sleeps.
    Home,
    Camp,
    DesertTemple,
    JungleTemple,
    Igloo,
    WitchHut,
    Outpost,
    Mansion,
    RuinedPortal,
    TrailRuins,
    Shipwreck,
    OceanRuins {
        warm: bool,
    },
    Monument,
    Mineshaft,
    Stronghold,
    TrialChambers,
    AncientCity,
    Fortress,
    Bastion,
    Fossil,
    EndCity,
    /// From a mod: something old, of stone.
    Ruins,
    /// One that's lit.
    Beacon(Beacon),
}

/// A lit beacon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beacon {
    /// How many steps are under it, up to four.
    pub steps: u8,
    pub metal: Metal,
    /// The colour of its beam, through whatever glass is over it.
    pub beam: u32,
}

/// What a beacon stands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metal {
    Iron,
    Gold,
    Emerald,
    Diamond,
    Netherite,
}

impl Thing {
    /// What a structure is, by its name without what it's from. Buried
    /// treasure isn't told of.
    pub fn of(structure: &str) -> Option<Thing> {
        use Thing::*;
        Some(match structure {
            "buried_treasure" => return None,
            "village_desert" => Village(Look::Desert),
            "village_savanna" => Village(Look::Acacia),
            "village_snowy" => Village(Look::Snowy),
            "village_taiga" => Village(Look::Spruce),
            "desert_pyramid" => DesertTemple,
            "jungle_pyramid" => JungleTemple,
            "igloo" => Igloo,
            "swamp_hut" => WitchHut,
            "pillager_outpost" => Outpost,
            "mansion" => Mansion,
            "trail_ruins" => TrailRuins,
            "ocean_ruin_warm" => OceanRuins { warm: true },
            "ocean_ruin_cold" => OceanRuins { warm: false },
            "monument" => Monument,
            "stronghold" => Stronghold,
            "trial_chambers" => TrialChambers,
            "ancient_city" => AncientCity,
            "fortress" => Fortress,
            "bastion_remnant" => Bastion,
            "nether_fossil" => Fossil,
            "end_city" => EndCity,
            name if name.starts_with("village") => Village(Look::Oak),
            name if name.starts_with("abandoned_camp") => Camp,
            name if name.starts_with("ruined_portal") => RuinedPortal,
            name if name.starts_with("shipwreck") => Shipwreck,
            name if name.starts_with("mineshaft") => Mineshaft,
            name if name.contains("village") || name.contains("town") => Village(Look::Oak),
            _ => Ruins,
        })
    }

    /// What's told of first, where there's more than there's room for.
    pub(crate) fn weight(self) -> u32 {
        use Thing::*;
        match self {
            EndCity | Mansion | AncientCity | Monument => 10,
            Village(_) | Bastion | Fortress | Stronghold => 9,
            DesertTemple | JungleTemple | Outpost | TrialChambers => 8,
            Home | Beacon(_) => 7,
            WitchHut | Igloo | Shipwreck | Mineshaft => 6,
            OceanRuins { .. } | Camp | RuinedPortal => 5,
            TrailRuins | Ruins | Fossil => 3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_a_mod_go_by_their_words() {
        assert_eq!(Place::of("autumn_woods"), Place::Dappled);
        assert_eq!(Place::of("volcanic_dunes"), Place::Desert);
        assert_eq!(Place::of("something_else"), Place::Plains);
        assert_eq!(Place::of("seasonal_forest"), Place::Forest);
        assert_eq!(Place::of("dead_sea"), Place::Ocean);
        assert_eq!(Place::of("basalt_wastes"), Place::Basalt);
        assert_eq!(Place::among("basalt_cliffs", true), Place::StonyPeaks);
        assert_eq!(Place::among("cherry_grove", true), Place::Cherry);
        assert_eq!(Thing::of("wizard_tower"), Some(Thing::Ruins));
        assert_eq!(Thing::of("buried_treasure"), None);
        assert_eq!(Thing::of("ruined_portal_swamp"), Some(Thing::RuinedPortal));
    }
}
