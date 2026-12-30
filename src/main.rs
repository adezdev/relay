/// The blank handoff that gets filled in when switching AI coding assistants.
const TEMPLATE: &str = "\
# Handoff

## Goal

## Current state

## Next steps

## Notes
";

fn main() {
    print!("{TEMPLATE}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_has_expected_headings_in_order() {
        let headings: Vec<&str> = TEMPLATE
            .lines()
            .filter(|line| line.starts_with('#'))
            .collect();

        assert_eq!(
            headings,
            [
                "# Handoff",
                "## Goal",
                "## Current state",
                "## Next steps",
                "## Notes",
            ]
        );
    }
}
