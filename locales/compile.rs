// Build checked, allocation-free label lookups from the bundled translations.
use serde_json::Value;
use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

type Messages = BTreeMap<String, String>;

fn read<T: serde::de::DeserializeOwned>(name: &str) -> T {
    let path = format!("locales/{name}.json");
    let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn catalog(id: &str, meta: &Value, source: &Messages) -> Messages {
    let mut messages: Messages = meta["base"].as_str().map(read).unwrap_or_default();
    messages.extend(read::<Messages>(id));
    for (name, original) in source {
        let text = messages
            .get(name)
            .unwrap_or_else(|| panic!("{id}: missing {name}"));
        assert!(!text.trim().is_empty(), "{id}: empty {name}");
        assert!(
            !text.replace("{}", "").contains(['{', '}']),
            "{id}: invalid braces in {name}"
        );
        assert_eq!(
            text.matches("{}").count(),
            original.matches("{}").count(),
            "{id}: wrong number of arguments for {name}"
        );
    }
    assert_eq!(messages.len(), source.len(), "{id}: extra translations");
    messages
}

pub fn compile() {
    println!("cargo:rerun-if-changed=locales");
    let mut languages: BTreeMap<String, Value> = read("languages");
    let dates: Value = read("formats");
    let source: Messages = read("en");
    // serde(other) must be last. Preserve the existing default for older settings.
    let uk = languages.remove_entry("uk").unwrap();
    let mut variants = String::new();
    let mut order = Vec::new();
    let mut formats = String::new();
    let mut tables = String::new();
    for (id, meta) in languages.into_iter().chain([uk]) {
        let variant = id
            .split('-')
            .map(|s| s[..1].to_uppercase() + &s[1..])
            .collect::<String>();
        if id == "uk" {
            variants.push_str("#[default] #[serde(other)]");
        }
        writeln!(variants, "#[serde(rename={id:?})] {variant},").unwrap();
        order.push(format!("Language::{variant}"));
        let messages = catalog(&id, &meta, &source);
        writeln!(tables, "&{:?},", messages.values().collect::<Vec<_>>()).unwrap();
        let data = &dates[&id];
        let field = |k: &str| meta[k].as_str().unwrap();
        let months = |k: &str| {
            data[k]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m.as_str().unwrap())
                .collect::<Vec<_>>()
        };
        writeln!(formats,"Locale {{code:{id:?}, locale:{:?}, name:{:?}, english:{:?}, rtl:{}, group:{:?}, secondary:{}, full:{:?}, short:{:?}, month:{:?}, short_month:{:?}}},",
            field("locale"),field("name"),field("english"),meta["rtl"].as_bool().unwrap_or(false),
            data["group"].as_str().unwrap(),data["secondary"].as_u64().unwrap(),
            months("full"),months("short"),months("month"),months("short_month")).unwrap();
    }
    let count = order.len();
    let mut code = format!(
        "
        #[derive(Default, Debug, Copy, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        #[repr(u8)] pub enum Language {{ {variants} }}
        pub const LANGUAGES: [Language; {count}] = [{}];
        static LOCALES: [Locale; {count}] = [{formats}];
        static MESSAGES: [&[&str]; {count}] = [{tables}];
    ",
        order.join(",")
    );
    for (index, (key, text)) in source.iter().enumerate() {
        let name = key.to_uppercase();
        writeln!(code, "const {name}: usize = {index};").unwrap();
        let arg_count = text.matches("{}").count();
        if arg_count == 0 {
            writeln!(
                code,
                "pub fn {key}()-> &'static str {{ current().message({name}) }}"
            )
            .unwrap();
        } else {
            let params = (0..arg_count)
                .map(|i| format!("arg{i}: impl std::fmt::Display"))
                .collect::<Vec<_>>();
            let args = (0..arg_count)
                .map(|i| format!("&arg{i}"))
                .collect::<Vec<_>>();
            writeln!(
                code,
                "pub fn {key}({})-> String {{ render(current().message({name}), &[{}]) }}",
                params.join(","),
                args.join(",")
            )
            .unwrap();
        }
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("locales.rs"),
        code,
    )
    .unwrap();
}
