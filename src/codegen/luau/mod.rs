//! A writer for Luau source that lays out the few statement shapes the generator uses the
//! way StyLua does.

mod names;
#[cfg(test)]
mod tests;

pub use names::{count, string, Names};

/// The column StyLua wraps at.
pub const LINE_WIDTH: usize = 100;
/// What StyLua counts a tab as.
pub const TAB_WIDTH: usize = 4;

#[derive(Default)]
pub struct Code {
    out: String,
    depth: usize,
}

impl Code {
    pub fn new() -> Code {
        Code::default()
    }

    /// A writer for the body of a function whose header is written afterwards.
    pub fn body() -> Code {
        Code {
            out: String::new(),
            depth: 1,
        }
    }

    pub fn finish(self) -> String {
        self.out
    }

    /// Adds code written separately, which carries its own indentation.
    pub fn append(&mut self, other: Code) {
        self.out.push_str(&other.out);
    }

    pub fn indent(&mut self) {
        self.depth += 1;
    }

    pub fn dedent(&mut self) {
        self.depth -= 1;
    }

    pub fn blank(&mut self) {
        self.out.push('\n');
    }

    pub fn line(&mut self, text: &str) {
        for _ in 0..self.depth {
            self.out.push('\t');
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    /// A line that opens a block.
    pub fn open(&mut self, text: &str) {
        self.line(text);
        self.indent();
    }

    /// A line that closes a block.
    pub fn close(&mut self, text: &str) {
        self.dedent();
        self.line(text);
    }

    /// A line that closes one block and opens the next, such as `else`.
    pub fn middle(&mut self, text: &str) {
        self.dedent();
        self.line(text);
        self.indent();
    }

    fn fits(&self, text: &str) -> bool {
        self.depth * TAB_WIDTH + text.chars().count() <= LINE_WIDTH
    }

    /// `before head(arguments)`. When that does not fit, the call moves to its own line if
    /// `before` is the left side of an assignment and the call fits there, and otherwise
    /// its arguments go one per line.
    pub fn call(&mut self, before: &str, head: &str, arguments: &[&str]) {
        let call = format!("{head}({})", arguments.join(", "));
        let one_line = format!("{before}{call}");
        if self.fits(&one_line) || arguments.is_empty() {
            self.line(&one_line);
            return;
        }
        if let Some(left) = before.strip_suffix(" = ") {
            let hangs = self.fits_indented(&call);
            // When even the opening of the call is too long for the first line, it moves
            // down and its arguments are broken there.
            if hangs || !self.fits(&format!("{before}{head}(")) {
                self.line(&format!("{left} ="));
                self.indent();
                self.call("", head, arguments);
                self.dedent();
                return;
            }
        }
        self.open(&format!("{before}{head}("));
        self.list(arguments);
        self.close(")");
    }

    /// One item per line, with commas between them.
    fn list<T: AsRef<str>>(&mut self, items: &[T]) {
        for (index, item) in items.iter().enumerate() {
            let comma = if index + 1 < items.len() { "," } else { "" };
            self.line(&format!("{}{comma}", item.as_ref()));
        }
    }

    fn fits_indented(&mut self, text: &str) -> bool {
        self.indent();
        let fits = self.fits(text);
        self.dedent();
        fits
    }

    /// `left = right`, with the right side on its own line when it does not fit.
    pub fn assign(&mut self, left: &str, right: &str) {
        let one_line = format!("{left} = {right}");
        if self.fits(&one_line) {
            self.line(&one_line);
            return;
        }
        self.line(&format!("{left} ="));
        self.indent();
        self.line(right);
        self.dedent();
    }

    /// Opens `if a or b then`, with one condition per line when it does not fit.
    pub fn if_any(&mut self, conditions: &[String]) {
        self.if_joined(conditions, "or");
    }

    /// The same for conditions that must all hold.
    pub fn if_all(&mut self, conditions: &[String]) {
        self.if_joined(conditions, "and");
    }

    fn if_joined(&mut self, conditions: &[String], operator: &str) {
        let one_line = format!("if {} then", conditions.join(&format!(" {operator} ")));
        if self.fits(&one_line) {
            self.open(&one_line);
            return;
        }
        self.open("if");
        for (index, condition) in conditions.iter().enumerate() {
            let lead = if index == 0 {
                String::new()
            } else {
                format!("{operator} ")
            };
            self.line(&format!("{lead}{condition}"));
        }
        self.close("then");
        self.indent();
    }

    /// Opens a function. When the header does not fit, a tuple of return types goes one
    /// type per line if it would not fit after the name alone, which is the test StyLua
    /// applies. The parameters then go one per line, with two exceptions that are StyLua's
    /// too: a header with no parameters has nothing to break and stays on its line
    /// however long, and one parameter stays beside the name when the tuple is broken and
    /// `head(parameter)` leaves a column free.
    pub fn function(&mut self, head: &str, parameters: &[String], returns: &str) {
        let together = parameters.join(", ");
        let one_line = format!("{head}({together}): {returns}");
        let types = tuple_types(returns);
        let hangs = types.len() > 1 && !self.fits(&format!("{head}: {returns}"));
        if self.fits(&one_line) || (parameters.is_empty() && !hangs) {
            self.open(&one_line);
            return;
        }
        let closing = if hangs {
            "): (".to_owned()
        } else {
            format!("): {returns}")
        };
        let beside = match parameters.len() {
            0 => true,
            1 => self.fits(&format!("{head}({together}) ")),
            _ => false,
        };
        if hangs && beside {
            self.open(&format!("{head}({together}{closing}"));
        } else {
            self.open(&format!("{head}("));
            self.list(parameters);
            self.close(&closing);
            self.indent();
        }
        if hangs {
            self.list(&types);
            self.close(")");
            self.indent();
        }
    }

    /// Opens a top-level function whose one parameter is a callback returning nothing, as
    /// the listener functions are. The thresholds follow StyLua 2.6 for a parameter named
    /// `listener` and a `() -> ()` return. StyLua measures the callback's parameters as
    /// written, indentation included, so this writes the layout it leaves alone. At a few
    /// widths it has none, and the function is marked for it to skip.
    pub fn function_taking_callback(
        &mut self,
        head: &str,
        parameter: &str,
        callback_parameters: &[String],
        returns: &str,
    ) {
        const OWN_LINE_UP_TO: usize = 105;
        const HUG_OPENING_UP_TO: usize = 85;
        // The callback is broken once this is reached by its width and what its
        // parameters carry as written: a tab for each and the last line break when the
        // callback is hugged, two tabs for each when it is nested.
        const BREAK_CALLBACK_FROM: usize = 110;

        let callback = format!("({}) -> ()", callback_parameters.join(", "));
        let opening = format!("{head}({parameter}: ");
        let one_line = format!("{opening}{callback}): {returns}");
        if self.fits(&one_line) {
            self.open(&one_line);
            return;
        }
        let width = opening.chars().count() + callback.chars().count();
        let count = callback_parameters.len();
        let can_hug = opening.chars().count() < HUG_OPENING_UP_TO;
        let hugged_stays = can_hug && width + count + 1 >= BREAK_CALLBACK_FROM;
        let nested_stays = !can_hug || width + 2 * count + 1 < BREAK_CALLBACK_FROM;
        if width <= OWN_LINE_UP_TO || count == 0 {
            self.open(&format!("{head}("));
            self.line(&format!("{parameter}: {callback}"));
        } else if hugged_stays {
            self.open(&format!("{opening}("));
            self.list(callback_parameters);
            self.close(&format!(") -> ()): {returns}"));
            self.indent();
            return;
        } else {
            if !nested_stays {
                self.line("-- stylua: ignore");
            }
            self.open(&format!("{head}("));
            self.open(&format!("{parameter}: ("));
            self.list(callback_parameters);
            self.close(") -> ()");
        }
        self.close(&format!("): {returns}"));
        self.indent();
    }

    /// `head = { members }`, a type alias for a table with one member per line. StyLua moves
    /// the whole table under the `=` when a member's line is over the width, counting the
    /// tab as one column and the first member's line as one column longer than it is.
    pub fn table_type(&mut self, head: &str, members: &[String]) {
        let hangs = members.iter().enumerate().any(|(index, member)| {
            let first = usize::from(index == 0);
            "\t,".len() + member.chars().count() + first > LINE_WIDTH
        });
        if hangs {
            self.line(&format!("{head} ="));
            self.indent();
            self.table("{", members, "}");
            self.dedent();
        } else {
            self.table(&format!("{head} = {{"), members, "}");
        }
    }

    /// `head = generic<argument>`, a type alias, with the argument on its own line when
    /// that does not fit.
    pub fn generic_type(&mut self, head: &str, generic: &str, argument: &str) {
        let one_line = format!("{head} = {generic}<{argument}>");
        if self.fits(&one_line) {
            self.line(&one_line);
            return;
        }
        self.open(&format!("{head} = {generic}<"));
        self.line(argument);
        self.close(">");
    }

    /// `head = (parameters) -> returns`, a type alias for a function. When it does not fit,
    /// the parameters go one per line, which is where StyLua breaks it.
    pub fn function_type(&mut self, head: &str, parameters: &[String], returns: &str) {
        let one_line = format!("{head} = ({}) -> {returns}", parameters.join(", "));
        if self.fits(&one_line) || parameters.is_empty() {
            self.line(&one_line);
            return;
        }
        self.open(&format!("{head} = ("));
        self.list(parameters);
        self.close(&format!(") -> {returns}"));
    }

    /// `return a, b`, with one value per line after the first when it does not fit.
    pub fn returns(&mut self, values: &[String]) {
        let one_line = format!("return {}", values.join(", "));
        if self.fits(&one_line) || values.len() < 2 {
            self.line(&one_line);
            return;
        }
        self.line(&format!("return {},", values[0]));
        self.indent();
        self.list(&values[1..]);
        self.dedent();
    }

    /// A table constructor with one entry per line, which is how StyLua leaves a table that
    /// is already written that way, or `{}` without any. `open` ends with `{` and `close` starts with `}`. A
    /// declaration too long for its line has the whole table moved down.
    pub fn table(&mut self, open: &str, entries: &[String], close: &str) {
        if entries.is_empty() {
            self.line(&format!("{open}{close}"));
            return;
        }
        let hung = open.strip_suffix(" = {").filter(|_| !self.fits(open));
        if let Some(left) = hung {
            self.line(&format!("{left} ="));
            self.indent();
        }
        self.open(if hung.is_some() { "{" } else { open });
        for entry in entries {
            self.line(&format!("{entry},"));
        }
        self.close(close);
        if hung.is_some() {
            self.dedent();
        }
    }
}

/// The types in `(A, B)`, or the text itself when it is not a tuple.
fn tuple_types(returns: &str) -> Vec<&str> {
    let Some(inner) = returns
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
    else {
        return vec![returns];
    };
    let mut types = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (index, character) in inner.char_indices() {
        match character {
            '(' | '{' | '<' => depth += 1,
            ')' | '}' | '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                types.push(inner[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    types.push(inner[start..].trim());
    types
}
