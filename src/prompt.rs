//! The questions `rsail new` and `rsail docker` ask, with the framework's prompt theme. Pressing Ctrl+C or Esc
//! cancels the command.

use anyhow::Result;

/// The developer cancelled a question.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the command was cancelled")
    }
}

impl std::error::Error for Cancelled {}

fn answered<T>(answer: std::io::Result<T>) -> Result<T> {
    match answer {
        Ok(answer) => Ok(answer),
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => Err(Cancelled.into()),
        Err(error) => Err(error.into()),
    }
}

pub fn confirm(question: &str, default: bool) -> Result<bool> {
    crate::style::before_prompt(1);
    answered(cliclack::confirm(question).initial_value(default).interact())
}

/// Pick one of `options`, each a value, a label, and a hint shown beside it.
pub fn select<T: Clone + Eq>(question: &str, options: &[(T, &str, &str)], default: T) -> Result<T> {
    crate::style::before_prompt(options.len());
    let mut select = cliclack::select(question).initial_value(default);
    for (value, label, hint) in options {
        select = select.item(value.clone(), *label, *hint);
    }
    answered(select.interact())
}

/// Pick any of `options`, each a value, a label, and a hint shown beside it. `defaults` start checked,
/// and picking none is allowed.
pub fn multiselect<T: Clone + Eq>(question: &str, options: &[(T, &str, &str)], defaults: &[T]) -> Result<Vec<T>> {
    crate::style::before_prompt(options.len());
    let mut select = cliclack::multiselect(question)
        .required(false)
        .initial_values(defaults.to_vec());
    for (value, label, hint) in options {
        select = select.item(value.clone(), *label, *hint);
    }
    answered(select.interact())
}

pub fn text(
    question: &str,
    placeholder: &str,
    validate: impl Fn(&String) -> Result<(), String> + 'static,
) -> Result<String> {
    crate::style::before_prompt(1);
    answered(
        cliclack::input(question)
            .placeholder(placeholder)
            .validate(move |value: &String| validate(value))
            .interact(),
    )
}

/// Pick one of `options` by typing part of its label, each a value, a label, and a hint.
pub fn search<T: Clone + Eq>(question: &str, options: &[(T, &str, &str)]) -> Result<T> {
    let rows = usize::from(console::Term::stderr().size().0);
    let visible = rows.saturating_sub(8).clamp(3, 10);
    crate::style::before_prompt(visible + 1);
    let mut select = cliclack::select(question).filter_mode().max_rows(visible);
    for (value, label, hint) in options {
        select = select.item(value.clone(), *label, *hint);
    }
    answered(select.interact())
}

/// Like [`text`], but an empty answer is fine.
pub fn optional_text(
    question: &str,
    placeholder: &str,
    validate: impl Fn(&String) -> Result<(), String> + 'static,
) -> Result<String> {
    crate::style::before_prompt(1);
    answered(
        cliclack::input(question)
            .placeholder(placeholder)
            .required(false)
            .validate(move |value: &String| validate(value))
            .interact(),
    )
}
