//! Inventory: which compute programs in a `known-shaders.bin` only clear or copy.
use std::io::Read;
use victory_shader::{Container, native_programs, pass_kind};
fn main() {
    let path = std::env::args().nth(1).expect("known-shaders.bin");
    let mut f = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut head = [0u8; 37];
    let mut seen = std::collections::HashSet::new();
    let (mut total, mut clears, mut copies) = (0, 0, 0);
    while f.read_exact(&mut head).is_ok() {
        let size = u32::from_le_bytes(head[33..37].try_into().unwrap()) as usize;
        let mut buf = vec![0u8; size];
        if f.read_exact(&mut buf).is_err() { break; }
        if head[0] != 5 || !seen.insert(head[1..33].to_vec()) { continue; }
        let hash = &victory_hex(&head[1..9]);
        let Ok(c) = Container::parse(&buf) else { continue };
        let Some(part) = c.native_part() else { continue };
        let Ok(progs) = native_programs(part.data) else { continue };
        for p in progs {
            total += 1;
            let kind = pass_kind::classify_code(&p.patched_code(), p.wave64);
            let threads = match &p.io { victory_shader::native::StageIo::Cs(c) => Some(c.threads), _ => None };
            match kind {
                Some(pass_kind::PassKind::ZeroClear { .. }) => clears += 1,
                Some(pass_kind::PassKind::Copy { .. }) => copies += 1,
                None => continue,
            }
            let used: Vec<_> = p.used.iter().map(|u| format!("{:?}@{:?}{}", u.kind, u.root, u.slot)).collect();
            println!("{hash} {kind:?} threads={threads:?} {}", used.join(","));
        }
    }
    eprintln!("compute programs {total}: zero clears {clears}, copies {copies}");
}
fn victory_hex(b: &[u8]) -> String { b.iter().map(|x| format!("{x:02x}")).collect() }
