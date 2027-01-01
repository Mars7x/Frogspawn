use super::*;
use std::io::Write;

/// A jar with one block of each sort, all in one colour.
fn jar(folder: &Path) -> PathBuf {
    let mut paint = Cursor::new(Vec::new());
    let red = RgbaImage::from_pixel(16, 32, Rgba([200, 40, 40, 255]));
    red.write_to(&mut paint, ImageFormat::Png).unwrap();
    let cube = r##"{"textures":{"all":"#side","side":"minecraft:block/red"},"elements":[{
        "from":[0,0,0],"to":[16,16,16],"faces":{
            "up":{"texture":"#all"},"north":{"texture":"#all"},"east":{"texture":"#all"},
            "south":{"texture":"#all"}}}]}"##;
    let shown = |model: &str| format!(r#"{{"model":{{"type":"model","model":"{model}"}}}}"#);
    let words = r#"{"block.minecraft.red_wool":"Gray Wool","block.minecraft.tnt":"TNT",
        "block.minecraft.odd_door":"Odd Door","block.minecraft.gone":"Gone",
        "block.minecraft.round":"Round","block.minecraft.waxed_tnt":"Waxed TNT",
        "block.minecraft.copper_torch":"Copper Torch","item.minecraft.copper_ingot":"Copper Ingot",
        "block.minecraft.odd_door.locked":"Locked","item.minecraft.stick":"Stick"}"#;
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("lang/en_us.json", words.into()),
        ("textures/block/red.png", paint.get_ref().clone()),
        ("models/block/cube.json", cube.into()),
        (
            "models/block/child.json",
            br#"{"parent":"minecraft:block/cube"}"#.to_vec(),
        ),
        (
            "models/block/round.json",
            br##"{"parent":"block/round","textures":{"a":"#a"}}"##.to_vec(),
        ),
        (
            "models/item/door.json",
            br#"{"parent":"item/generated","textures":{"layer0":"block/red"}}"#.to_vec(),
        ),
        ("items/red_wool.json", shown("minecraft:block/child").into()),
        ("items/waxed_tnt.json", shown("block/cube").into()),
        ("items/tnt.json", shown("block/cube").into()),
        ("items/odd_door.json", shown("item/door").into()),
        ("items/copper_torch.json", shown("item/door").into()),
        ("items/copper_ingot.json", shown("item/door").into()),
        ("items/stick.json", shown("item/door").into()),
        ("items/round.json", shown("block/round").into()),
    ];
    let path = folder.join("a.jar");
    let mut jar = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, bytes) in files {
        let options = zip::write::SimpleFileOptions::default();
        jar.start_file(format!("{GAME}{name}"), options).unwrap();
        jar.write_all(&bytes).unwrap();
    }
    jar.finish().unwrap();
    path
}

#[test]
fn blocks_are_read_and_drawn() {
    let folder = tempfile::tempdir().unwrap();
    let (store, jar) = (Store::new(folder.path()), jar(folder.path()));
    let real = from_jar(&store, jar.clone()).unwrap().unwrap();
    let mut names: Vec<_> = real.blocks.iter().map(|one| (one.id, one.name)).collect();
    // Without the one that's twice there, and those with nothing to draw. Those
    // there are drawings of come first, and keep their names here.
    assert_eq!(names.pop(), Some(("odd_door", "Odd door")));
    names.sort_unstable();
    assert_eq!(
        names,
        [
            ("copper_ingot", "Copper ingot"),
            ("copper_torch", "Copper torch"),
            ("red-wool", "Grey wool"),
            ("tnt", "TNT"),
        ]
    );

    let draw = |id: &str| {
        let bytes = real.draw(id, 100).unwrap();
        image::load_from_memory(&bytes).unwrap().into_rgba8()
    };
    let block = draw("red-wool");
    let red = |x, y| block.get_pixel(x, y).0;
    // Its top, its left and its right, each darker than the last.
    let (top, left, right) = (red(50, 20), red(30, 60), red(70, 60));
    assert!(
        top[0] > left[0] && left[0] > right[0],
        "{top:?} {left:?} {right:?}"
    );
    assert_eq!((top[3], red(1, 1)[3]), (255, 0));
    // A large one, drawn in strips, is the same.
    let began = std::time::Instant::now();
    let large = image::load_from_memory(&real.draw("red-wool", 1840).unwrap());
    let large = large.unwrap().into_rgba8();
    println!("drawn in {:?}", began.elapsed());
    for (x, y) in [(50, 20), (30, 60), (70, 60), (50, 90), (1, 1)] {
        let there = large.get_pixel(x * 184 / 10 + 9, y * 184 / 10 + 9).0;
        assert_eq!(there, red(x, y), "at {x}, {y}");
    }
    // What's flat isn't shaded.
    assert_eq!(draw("odd_door").get_pixel(50, 50).0, [200, 40, 40, 255]);
    assert!(real.draw("gone", 100).is_none());

    // The next time, the jar isn't opened for any of that.
    let again = from_jar(&store, jar.clone()).unwrap().unwrap();
    assert_eq!(again.blocks.len(), real.blocks.len());
    assert_eq!(again.draw("red-wool", 100), real.draw("red-wool", 100));
    assert!(again.files.lock().unwrap().is_none());
    assert!(again.draw("red-wool", 40).is_some());
    assert!(again.files.lock().unwrap().is_some());
}

/// All of them on one picture, to look at: with the version's jar in `BLOCKS_OF`
/// and where to put it in `BLOCKS_TO`.
#[test]
#[ignore = "only for looking at"]
fn all_on_one_picture() {
    let jar = std::env::var_os("BLOCKS_OF").unwrap();
    let start = std::time::Instant::now();
    let folder = tempfile::tempdir().unwrap();
    let real = from_jar(&Store::new(folder.path()), jar.into());
    let real = real.unwrap().unwrap();
    eprintln!(
        "{} blocks, read in {:?}",
        real.blocks.len(),
        start.elapsed()
    );
    let (size, across) = (80, 30);
    let down = real.blocks.len().div_ceil(across) as u32;
    let mut all = RgbaImage::new(size * across as u32, size * down);
    let start = std::time::Instant::now();
    for (at, block) in real.blocks.iter().enumerate() {
        let own = block.tint;
        eprintln!("{}\t{own:06x}", block.id);
        let shades = behind::shades(own).map(|shade| shade.to_be_bytes());
        let (x, y) = ((at % across) as u32 * size, (at / across) as u32 * size);
        let behind = RgbaImage::from_fn(size - 4, size - 4, |x, y| {
            let part = (x + y) as f32 / (2 * size - 8) as f32;
            let [from, to] = shades.map(|shade| shade.map(f32::from));
            let mix = |at: usize| (from[at] + (to[at] - from[at]) * part) as u8;
            Rgba([mix(1), mix(2), mix(3), 255])
        });
        image::imageops::overlay(&mut all, &behind, x.into(), y.into());
        let picture = real.draw(block.id, (size - 4) * 3 / 4).unwrap();
        let picture = image::load_from_memory(&picture).unwrap();
        let (x, y) = (x + (size - 4) / 8, y + (size - 4) / 8);
        image::imageops::overlay(&mut all, &picture, x.into(), y.into());
    }
    eprintln!("drawn in {:?}", start.elapsed());
    all.save(std::env::var_os("BLOCKS_TO").unwrap()).unwrap();
}

/// Every picture a world's card can show, on one picture:
/// `BLOCKS_OF=client.jar ICONS_TO=icons.png`.
#[test]
#[ignore = "only for looking at"]
fn icons_on_one_picture() {
    let jar = std::env::var_os("BLOCKS_OF").unwrap();
    let folder = tempfile::tempdir().unwrap();
    let real = from_jar(&Store::new(folder.path()), jar.into());
    let real = real.unwrap().unwrap();
    let mut names: Vec<String> = crate::launcher::icons();
    let mut mobs: Vec<&String> = real.mobs.keys().collect();
    mobs.sort_unstable();
    names.extend(mobs.into_iter().map(|mob| format!("egg/{mob}")));
    let (size, across) = (160, 12);
    let down = names.len().div_ceil(across) as u32;
    let mut all = RgbaImage::from_pixel(size * across as u32, size * down, Rgba([30, 30, 31, 255]));
    let start = std::time::Instant::now();
    for (at, name) in names.iter().enumerate() {
        let drawn = match name.strip_prefix("block:") {
            Some(id) => {
                let block = real.blocks.iter().find(|block| block.game == id);
                block.and_then(|block| real.draw(block.id, size))
            }
            None => real.icon(name, size),
        };
        let drawn = drawn.unwrap_or_else(|| panic!("{name} isn’t there"));
        let picture = image::load_from_memory(&drawn).unwrap().into_rgba8();
        assert!(picture.pixels().any(|dot| dot.0[3] > 0), "{name} is empty");
        let (x, y) = ((at % across) as u32 * size, (at / across) as u32 * size);
        image::imageops::overlay(&mut all, &picture, x.into(), y.into());
    }
    eprintln!("{} drawn in {:?}", names.len(), start.elapsed());
    all.save(std::env::var_os("ICONS_TO").unwrap()).unwrap();
}
