//! A command line against the registry: the command, then each argument by its kind, taking
//! only the tokens the command needs (a `Rest` argument takes the line as typed).

use super::spec::{ArgKind, CommandSpec, CommandSpecs};
use super::token::Tokens;
use super::{CommandError, CommandErrorKind, Span, error};

/// One argument's value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgValue {
    Word(String),
    Integer(i64),
    /// The index of the choice in the argument's list.
    Choice(usize),
    /// The rest of the line, as typed.
    Rest(String),
    /// An optional argument left out.
    Absent,
}

/// A line that is a command the issuer may run, its arguments checked by kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedCommand {
    pub name: String,
    /// One per argument of the spec, in order.
    pub args: Vec<ArgValue>,
}

/// Parses `line` (without its leading `/`) against `specs`, refused past `max_bytes`. A
/// command for which `may_run` is false is [`CommandErrorKind::UnknownCommand`], exactly as a
/// command that does not exist: nothing after its name is looked at.
pub fn parse(
    line: &str,
    max_bytes: usize,
    specs: &CommandSpecs,
    may_run: impl Fn(&CommandSpec) -> bool,
) -> Result<ParsedCommand, CommandError> {
    let mut tokens = Tokens::new(line, max_bytes)?;
    let end = Span::new(line.len(), line.len());
    let first = match tokens.next_token() {
        None => return Err(error(CommandErrorKind::Empty, end)),
        Some(first) => first?,
    };
    let Some(spec) = specs.get(&first.text).filter(|spec| may_run(spec)) else {
        return Err(error(CommandErrorKind::UnknownCommand, first.span));
    };
    let missing = |name: &str| {
        error(
            CommandErrorKind::MissingArgument {
                name: name.to_owned(),
            },
            end,
        )
    };
    let mut values = Vec::with_capacity(spec.args.len());
    for arg in &spec.args {
        if let ArgKind::Rest = arg.kind {
            match tokens.rest() {
                Some((text, _)) => values.push(ArgValue::Rest(text.to_owned())),
                None if arg.optional => values.push(ArgValue::Absent),
                None => return Err(missing(&arg.name)),
            }
            continue;
        }
        let token = match tokens.next_token() {
            None if arg.optional => {
                values.push(ArgValue::Absent);
                continue;
            }
            None => return Err(missing(&arg.name)),
            Some(token) => token?,
        };
        let value = match &arg.kind {
            ArgKind::Word => ArgValue::Word(token.text),
            ArgKind::Integer { min, max } => {
                let number = token
                    .text
                    .parse::<i64>()
                    .map_err(|_| error(CommandErrorKind::NotAnInteger, token.span))?;
                if !(*min..=*max).contains(&number) {
                    return Err(error(
                        CommandErrorKind::OutOfRange {
                            min: *min,
                            max: *max,
                        },
                        token.span,
                    ));
                }
                ArgValue::Integer(number)
            }
            ArgKind::Choice(choices) => choices
                .iter()
                .position(|choice| *choice == token.text)
                .map(ArgValue::Choice)
                .ok_or_else(|| error(CommandErrorKind::NotAChoice, token.span))?,
            ArgKind::Rest => ArgValue::Absent,
        };
        values.push(value);
    }
    if let Some(start) = tokens.next_start() {
        let span = match tokens.next_token() {
            Some(Ok(extra)) => extra.span,
            _ => Span::new(start, line.len()),
        };
        return Err(error(CommandErrorKind::UnexpectedArgument, span));
    }
    Ok(ParsedCommand {
        name: spec.name.clone(),
        args: values,
    })
}
