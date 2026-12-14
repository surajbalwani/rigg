//! `dotnet tool list -g`: two header lines (names, dashes), then one row per tool.

use super::EcoTool;

pub fn parse(out: &str) -> Vec<EcoTool> {
    let mut lines = out.lines();
    // Everything up to and including the dashes line is header.
    if !lines.any(|l| l.trim_start().starts_with("---")) {
        return Vec::new();
    }
    let mut v = Vec::new();
    for line in lines {
        let mut cols = line.split_whitespace();
        let (Some(name), Some(version)) = (cols.next(), cols.next()) else {
            continue;
        };
        if !version.starts_with(|c: char| c.is_ascii_digit()) {
            continue;
        }
        let bins: Vec<String> = cols
            .flat_map(|c| c.split(','))
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .collect();
        v.push(EcoTool {
            name: name.to_string(),
            version: version.to_string(),
            bins,
        });
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const REAL: &str = include_str!("../fixtures/dev-pc-2026-11-21/dotnet-tool-list-g.txt");

    #[test]
    fn the_real_output_is_headers_only() {
        assert!(parse(REAL).is_empty());
    }

    #[test]
    fn parses_rows_with_one_or_many_commands() {
        let out = "Package Id      Version      Commands\r\n\
                   -------------------------------------\r\n\
                   dotnet-ef       9.0.0        dotnet-ef\r\n\
                   powershell      7.5.0        pwsh, pwsh-preview\r\n\
                   dotnet-outdated-tool   4.6.4-beta.1   dotnet-outdated\r\n";
        let v = parse(out);
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].name, "dotnet-ef");
        assert_eq!(v[0].version, "9.0.0");
        assert_eq!(v[0].bins, ["dotnet-ef"]);
        assert_eq!(v[1].bins, ["pwsh", "pwsh-preview"]);
        assert_eq!(v[2].version, "4.6.4-beta.1");
    }

    #[test]
    fn junk_and_missing_header_give_nothing() {
        assert!(parse("").is_empty());
        assert!(
            parse("dotnet-ef 9.0.0 dotnet-ef").is_empty(),
            "no header, not trusted"
        );
        assert!(
            parse("Package Id Version Commands\n---\nonlyname\nbad  notaversion cmd\n").is_empty()
        );
        let v = parse("h\n---\ntool 1.0.0\n");
        assert_eq!(v[0].bins, Vec::<String>::new());
    }

    proptest! {
        #[test]
        fn never_panics(s in "\\PC{0,200}") {
            let _ = parse(&s);
        }
    }
}
