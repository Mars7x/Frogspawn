//! Asks the real servers, so only when told to:
//! `cargo test -p frogspawn-core --test internet -- --ignored`

use frogspawn_core::fetch::{Fetcher, Progress};
use frogspawn_core::installation;
use frogspawn_core::loader::{Kind, describe, offered};
use frogspawn_core::modrinth::{Search, Sort, search};
use frogspawn_core::mods::{Fit, Next, apply, fits, list, updates, wanted};
use frogspawn_core::store::Store;

#[test]
#[ignore = "uses the internet"]
fn a_mod_and_a_shader_go_in() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path());
    let fetcher = Fetcher::default();
    let offered = offered(&fetcher, &store).unwrap();
    for kind in [Kind::Fabric, Kind::NeoForge] {
        for game in ["1.21.1", "26.4.1"] {
            println!("{game}: {:?}", offered.of(kind, game));
            assert!(offered.has(kind, game), "{kind:?} {game}");
        }
    }
    let find = |sort, words: &str| {
        let search = Search {
            sort,
            words: words.to_owned(),
            about: None,
            game: Some("1.21.1".to_owned()),
            loaders: Vec::new(),
            skip: 0,
        };
        let found = self::search(&fetcher, &search).unwrap();
        println!("{words}: {} of {}", found.hits[0].title, found.total);
        found.hits[0].id.clone()
    };
    let mut one = installation::create(&store, "One", "hill", "1.21.1").unwrap();
    for (sort, words) in [
        (Sort::Mod, "mod menu"),
        (Sort::Shaders, "complementary"),
        (Sort::Textures, "fresh animations"),
    ] {
        let id = find(sort, words);
        let was = list(&store, &one);
        let mut all = was.clone();
        let want = wanted(&fetcher, &offered, &one, &all, &id, sort).unwrap();
        for new in &want.new {
            println!(
                "  {} ({}), helper {}",
                new.added.name, new.added.file, new.added.helper
            );
        }
        all.extend(want.new.iter().map(|new| new.added.clone()));
        let next = Next {
            was,
            version: one.version.clone(),
            loader: want.loader.or(one.loader.clone()),
            all,
            new: want.new,
            files: Vec::new(),
        };
        apply(&fetcher, &store, &mut one, next, None, &Progress::default()).unwrap();
    }
    let all = list(&store, &one);
    println!("{:?}, {} in all", one.loader, all.len());
    assert!(all.iter().all(|added| added.from.is_some()));
    let loader = one.loader.clone().unwrap();
    describe(&fetcher, &store, &loader, "1.21.1", &Progress::default()).unwrap();
    let newer = updates(&fetcher, &one, &all).unwrap();
    println!("ready {}, held {:?}", newer.ready.len(), newer.held);
    let to = offered.of(loader.kind, "26.4.1");
    for (file, fit) in fits(&fetcher, &all, "26.4.1", to.as_ref()).unwrap() {
        println!("  {file} on 26.4.1: {}", matches!(fit, Fit::Works(_)));
    }
}
