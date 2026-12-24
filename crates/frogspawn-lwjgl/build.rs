//! Writes the functions Java calls for all of OpenGL and OpenAL, from the
//! lists of them beside this file.

use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;

/// One line of a list.
struct Function<'a> {
    class: &'a str,
    name: &'a str,
    given: &'a str,
    back: &'a str,
}

fn read(list: &str) -> Vec<Function<'_>> {
    let mut class = "";
    let mut all = Vec::new();
    for line in list.lines().filter(|line| !line.starts_with('#')) {
        match line.strip_prefix("  ") {
            None => class = line,
            Some(line) => {
                let mut words = line.split(' ');
                let name = words.next().unwrap();
                let given = words.next().unwrap().trim_matches('-');
                let back = words.next().unwrap_or("V");
                all.push(Function {
                    class,
                    name,
                    given,
                    back,
                });
            }
        }
    }
    all
}

/// What a Java letter is in Rust.
fn kind(letter: char) -> &'static str {
    match letter {
        'I' => "i32",
        'J' => "isize",
        'F' => "f32",
        'D' => "f64",
        'S' => "i16",
        'B' => "i8",
        'Z' => "u8",
        'L' | 'T' => "Object",
        other => panic!("the letter {other}"),
    }
}

/// The name Java looks for. One that others share has what it's given in it.
fn exported(package: &str, one: &Function, last: &str, shared: bool) -> String {
    let name = one.name.replace('_', "_1");
    let mut full = format!("Java_org_lwjgl_{package}_{}_n{name}", one.class);
    if shared {
        full.push_str("__");
        for letter in one.given.chars() {
            match letter {
                'L' => full.push_str("Ljava_nio_ByteBuffer_2"),
                other => full.push(other),
            }
        }
        full.push_str(last);
    }
    full
}

/// `package`'s functions. OpenGL's are each given their address as `last`,
/// which is none for OpenAL's: they're found by name.
fn write(package: &str, list: &str, last: &str) -> String {
    let all = read(list);
    let mut names = HashMap::new();
    for one in &all {
        *names.entry((one.class, one.name)).or_insert(0) += 1;
    }
    let mut code = String::new();
    for one in &all {
        let Function {
            name, given, back, ..
        } = one;
        let full = exported(package, one, last, names[&(one.class, *name)] > 1);
        let letters: Vec<char> = given.chars().collect();
        let mut takes: String = letters
            .iter()
            .enumerate()
            .map(|(at, letter)| format!(", a{at}: {}", kind(*letter)))
            .collect();
        let at = match last {
            "" => format!("find(&AT, c\"{name}\")"),
            _ => {
                takes.push_str(", at: isize");
                "at".to_owned()
            }
        };
        let put = back.starts_with(|letter: char| letter.is_lowercase());
        let back = &*back.to_uppercase();
        let gives = match back {
            "V" => String::new(),
            other => format!(" -> {}", kind(other.chars().next().unwrap())),
        };
        // The call itself, with the first `count` of what it's given.
        let call = |count: usize, more: &[(&str, &str)], back: &str| {
            let kinds = letters[..count].iter().map(|letter| kind(*letter));
            let kinds: Vec<_> = kinds.chain(more.iter().map(|more| more.0)).collect();
            let values = (0..count).map(|at| format!("a{at}"));
            let values: Vec<_> = values
                .chain(more.iter().map(|more| more.1.to_owned()))
                .collect();
            format!(
                "std::mem::transmute::<isize, unsafe extern \"C\" fn({}){back}>({at})({})",
                kinds.join(", "),
                values.join(", ")
            )
        };
        let body = match (back, letters.iter().position(|letter| *letter == 'L')) {
            // Memory of the graphics card's, for Java to write to. A range's
            // length is one of the things OpenGL is told; otherwise it comes
            // after them.
            ("L", Some(buffer)) => {
                let (count, size) = match name.contains("Range") {
                    true => (buffer, 2),
                    false => (buffer - 1, buffer - 1),
                };
                let call = call(count, &[], " -> isize");
                format!("java::buffer(env, {call}, a{size}, a{buffer})")
            }
            ("L", None) => {
                let size = letters.len() - 1;
                let call = call(size, &[("*mut isize", "&mut found")], "");
                format!(
                    "let mut found = 0; {call}; java::buffer(env, found, a{size}, std::ptr::null_mut())"
                )
            }
            _ if put => {
                let kind = kind(back.chars().next().unwrap());
                let call = call(letters.len(), &[(&format!("*mut {kind}"), "&mut put")], "");
                format!("let mut put: {kind} = Default::default(); {call}; put")
            }
            ("T", _) => format!("java::text(env, {})", call(letters.len(), &[], " -> isize")),
            _ => call(letters.len(), &[], &gives),
        };
        let own = match last {
            "" => "static AT: AtomicIsize = AtomicIsize::new(0); ",
            _ => "",
        };
        writeln!(
            code,
            "#[unsafe(no_mangle)] pub unsafe extern \"system\" fn {full}(env: Env, _: Object{takes}){gives} \
             {{ unsafe {{ let _ = env; {own}{body} }} }}"
        )
        .unwrap();
    }
    code
}

fn main() {
    let to = std::env::var_os("OUT_DIR").unwrap();
    for (package, last) in [("opengl", "J"), ("openal", "")] {
        let from = format!("{package}.txt");
        println!("cargo:rerun-if-changed={from}");
        let list = std::fs::read_to_string(&from).unwrap();
        let code = write(package, &list, last);
        std::fs::write(Path::new(&to).join(format!("{package}.rs")), code).unwrap();
    }
}
