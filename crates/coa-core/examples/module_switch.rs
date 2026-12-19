//! Switches a module of a server from the command line, the way the Modules page does, then prints the cards.
//! usage: module_switch <server folder> [<module id> <on|off|remove>]
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = Path::new(args.first().expect("server folder"));
    let meta = coa_core::registry::metadata_dir_for(root).unwrap();
    if let [_, id, what] = args.as_slice() {
        let done = match what.as_str() {
            "on" => coa_core::modules::switch(root, &meta, id, true),
            "off" => coa_core::modules::switch(root, &meta, id, false),
            "remove" => coa_core::plugins::remove(root, id),
            other => panic!("on, off or remove, not {other}"),
        };
        println!("{id} {what}: {done:?}");
    }
    for m in coa_core::modules::list(root).iter().filter(|m| !m.hidden) {
        println!(
            "{:16} {:?} installed={} enabled={} removable={} missing={} {}",
            m.id, m.component_type, m.installed, m.enabled, m.can_remove, m.missing, m.compatibility
        );
    }
}
