//! Reading a script: from its text to one flat list of the expressions in it, with every variable
//! already found. What they are is for [`super::judge`] to say.
//!
//! **Text that is made to break this mostly doesn't, but only a program of its own is safe from it**
//! ([`super::check_apart`]). The parser stops at 64 levels of nesting by itself. The one shape it
//! reads without that limit is a long row of operators (`1+1+1…`), and giving that back would
//! overflow the stack, so [`too_long`] refuses it before, at the length where Luau itself refuses
//! it. A panic of the parser is caught, and the script then counts as unread. Never ask the parser
//! where an expression starts or ends, only a token: with backtick texts inside each other, each
//! one doubles the time that takes.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use full_moon::LuaVersion;
use full_moon::ast::luau::{
    ConditionBinding, GenericDeclaration, GenericParameterInfo, IndexedTypeInfo, TypeFieldKey,
    TypeInfo, TypeSpecifier,
};
use full_moon::ast::punctuated::Punctuated;
use full_moon::ast::{
    Ast, BinOp, Block, Call, Expression, Field, FunctionArgs, FunctionBody, Index, LastStmt,
    Parameter, Prefix, Stmt, Suffix, UnOp, Var as Target,
};
use full_moon::tokenizer::{
    InterpolatedStringKind, Lexer, LexerResult, Symbol, Token, TokenReference, TokenType,
};
use full_moon::visitors::Visitor;

/// The most operators in a row that are read. Luau refuses an expression at about as many.
const MOST_OPERATORS: usize = 1_000;
/// Enough for 64 levels of nesting and [`MOST_OPERATORS`], in a debug build too.
const STACK: usize = 64 << 20;
/// How many `IsA` facts about one variable count at once.
const MOST_FACTS: usize = 16;
/// How many places that can't be read are named.
const MOST_UNREAD: usize = 5;
/// The functions that call another one with the rest of what they are given: which argument that
/// one is, and where its own begin.
const PASS_ON: [(&str, &str, usize, usize); 5] = [
    ("", "pcall", 0, 1),
    ("", "xpcall", 0, 2),
    ("task", "spawn", 0, 1),
    ("task", "defer", 0, 1),
    ("task", "delay", 1, 2),
];

/// Where an expression is in [`Script::nodes`]. What an expression is made of comes before it.
pub(super) type NodeId = usize;
/// Where a variable is in [`Script::vars`].
pub(super) type VarId = usize;
/// A part of the text, in bytes.
pub(super) type Span = Range<usize>;

/// What is done with a member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Use {
    Read,
    Called,
    Set,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Operator {
    And,
    Or,
    /// `..`
    Join,
    /// `==`, `<` and so on.
    Compare,
    Math(&'static str),
}

#[derive(Debug)]
pub(super) enum Kind {
    Nil,
    /// A number, `true`, `false` or a function.
    Plain,
    /// `Some` for the text itself; `None` for one with escapes or code in it.
    Text(Option<Span>),
    /// `{…}`, with what is in it.
    Table(Vec<(Key, NodeId)>),
    Local {
        var: VarId,
        /// What an `IsA` around it says it is.
        fact: Option<usize>,
        /// Whether this is in another function than the variable's own, and so can run later.
        elsewhere: bool,
    },
    Global,
    Member {
        on: NodeId,
        sign: char,
        usage: Use,
    },
    /// `on[key]`
    Element {
        on: NodeId,
        key: NodeId,
        usage: Use,
    },
    Call {
        callee: NodeId,
        args: Vec<NodeId>,
    },
    Binary {
        operator: Operator,
        left: NodeId,
        right: NodeId,
    },
    Minus(NodeId),
    /// An `if` expression: one of these.
    OneOf(Vec<NodeId>),
    /// `value :: Widget`
    Cast(NodeId, Type),
    /// `...`, or something this can't read.
    Unknown,
}

#[derive(Debug)]
pub(super) struct Node {
    pub kind: Kind,
    /// The name a finding is about: of a member or a global, or a whole text.
    pub name: Span,
    /// From where the expression starts.
    pub start: usize,
}

/// Where something is in a table that is written out.
#[derive(Debug)]
pub(super) enum Key {
    /// Its number among those without a key.
    Number(usize),
    /// `name = value`
    Name(Span),
    /// `[key] = value`
    Of(NodeId),
}

/// A type as the script writes it.
#[derive(Debug, Clone)]
pub(super) enum Type {
    /// `Widget`
    Named(Span),
    /// `Enum.Finish`
    Enum(Span),
    /// `{Widget}`
    List(Box<Type>),
    /// `typeof(expression)`
    Of(NodeId),
    /// Anything else.
    Any,
}

/// Where a variable gets a value from.
#[derive(Debug)]
pub(super) enum Def {
    Nil,
    Value(NodeId),
    /// The key of a `for … in` loop over this.
    Index(NodeId),
    /// The value of one.
    Item(NodeId),
    /// A parameter, by number, of the function that is connected to this event.
    Event(NodeId, usize),
    /// `self` in a function on this.
    Itself(NodeId),
    Unknown,
}

#[derive(Debug, Default)]
pub(super) struct Variable {
    pub defs: Vec<Def>,
    pub annotation: Option<Type>,
    /// Whether it is given to `setmetatable`.
    pub has_metatable: bool,
    /// Whether it gets another value after it was declared.
    pub is_set_again: bool,
    /// The same in another function than the one that declares it. Any call or wait can run that.
    pub is_set_elsewhere: bool,
    /// Whether another function than the one that declares it uses it.
    pub is_used_elsewhere: bool,
    /// The function that declares it.
    function: usize,
    /// The innermost fact about it, while reading.
    fact: Option<usize>,
}

/// `variable:IsA("Widget")` is true somewhere.
#[derive(Debug)]
pub(super) struct Fact {
    pub class: Span,
    /// The fact around this one.
    pub outer: Option<usize>,
    /// The variable gets another value there, so it says nothing.
    pub spoiled: bool,
    depth: usize,
}

/// The name of a type somewhere in the script, for judging.
#[derive(Debug)]
pub(super) struct TypeName {
    pub name: Span,
    /// Whether `Enum.` is in front.
    pub of_enum: bool,
}

/// A place that couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Unread {
    pub at: usize,
    pub why: &'static str,
}

#[derive(Debug, Default)]
pub(super) struct Script {
    pub nodes: Vec<Node>,
    pub vars: Vec<Variable>,
    pub facts: Vec<Fact>,
    pub type_names: Vec<TypeName>,
    /// Types the script declares, with its generics.
    pub own_types: HashSet<String>,
    /// Global variables the script sets.
    pub own_globals: HashSet<String>,
    /// Every name the script gives to a field of something.
    pub own_fields: HashSet<String>,
    /// What the script puts in a member or an element, by that.
    pub written: HashMap<NodeId, NodeId>,
    /// Everything that the script can reach in another way too from there on: what it puts in a
    /// table or gives another type.
    pub stored: Vec<NodeId>,
    /// What its functions return, and it itself.
    pub returned: Vec<NodeId>,
    /// The first places that couldn't be read.
    pub unread: Vec<Unread>,
    /// Then the beginning of the line from which nothing is judged.
    pub judged_until: Option<usize>,
}

/// Reads `text`, which has no byte order mark any more.
pub(super) fn read(text: &str) -> std::io::Result<Script> {
    std::thread::scope(|scope| {
        let reading = std::thread::Builder::new()
            .name("read-script".into())
            .stack_size(STACK)
            .spawn_scoped(scope, || read_here(text))?;
        Ok(reading.join().unwrap_or_else(|_| Script {
            unread: vec![Unread {
                at: 0,
                why: "the parser gave up, and doesn't say where",
            }],
            judged_until: Some(0),
            ..Script::default()
        }))
    })
}

fn read_here(text: &str) -> Script {
    let tokens = match Lexer::new(text, LuaVersion::luau()).collect() {
        LexerResult::Ok(tokens) | LexerResult::Recovered(tokens, _) => tokens,
        LexerResult::Fatal(_) => Vec::new(),
    };
    if let Some(at) = too_long(&tokens) {
        return Script {
            unread: vec![Unread {
                at,
                why: "there are more operators in a row than Luau itself takes",
            }],
            judged_until: Some(0),
            ..Script::default()
        };
    }
    let text = without_attributes(text, &tokens);
    let parsed = full_moon::parse_fallible(&text, LuaVersion::luau());
    let mut faults: Vec<Unread> = Vec::new();
    for error in parsed.errors() {
        let (range, why) = match error {
            full_moon::Error::AstError(error) => (
                error.range(),
                if error.error_message().contains("recursion depth") {
                    "it is nested deeper than this check reads"
                } else {
                    "this isn't Luau that this check can read"
                },
            ),
            full_moon::Error::TokenizerError(error) => {
                (error.range(), "there is something here that isn't Luau")
            }
        };
        let at = range.0.bytes();
        faults.push(Unread { at, why });
    }
    faults.sort_by_key(|place| place.at);
    // One for each line.
    let mut unread: Vec<Unread> = Vec::new();
    let mut next_line = 0;
    for fault in faults {
        if fault.at < next_line {
            continue;
        }
        if unread.len() == MOST_UNREAD {
            break;
        }
        next_line = text[fault.at..]
            .find('\n')
            .map_or(usize::MAX, |end| fault.at + end + 1);
        unread.push(fault);
    }
    let after = (unread.first()).map(|place| left_out(&text, &tokens, parsed.ast(), place.at));
    let maybe_set = after.map_or_else(HashSet::new, |after| set_after(&text, &tokens, after));
    let mut reader = Reader {
        text: &text,
        script: Script {
            unread,
            judged_until: after.map(|at| readable_until(&text, at)),
            own_globals: maybe_set.iter().map(|name| name.to_string()).collect(),
            ..Script::default()
        },
        maybe_set,
        names: HashMap::new(),
        scope: Vec::new(),
        functions: 0,
        function: 0,
        passed_on: Vec::new(),
    };
    reader.block(parsed.ast().nodes());
    for (call, var) in reader.passed_on {
        // It can be another function by then.
        if reader.script.vars[var].defs.len() > 1 {
            reader.script.nodes[call].kind = Kind::Unknown;
        }
    }
    reader.script
}

/// Where a row of more than [`MOST_OPERATORS`] operators starts, brackets inside it left out.
fn too_long(tokens: &[Token]) -> Option<usize> {
    let mut rows = vec![0];
    for token in tokens {
        let TokenType::Symbol { symbol } = token.token_type() else {
            continue;
        };
        match symbol {
            Symbol::LeftParen | Symbol::LeftBrace | Symbol::LeftBracket => rows.push(0),
            Symbol::RightParen | Symbol::RightBrace | Symbol::RightBracket => {
                if rows.len() > 1 {
                    rows.pop();
                }
            }
            Symbol::Plus
            | Symbol::Minus
            | Symbol::Star
            | Symbol::Slash
            | Symbol::DoubleSlash
            | Symbol::Percent
            | Symbol::Caret
            | Symbol::TwoDots
            | Symbol::TwoEqual
            | Symbol::TildeEqual
            | Symbol::LessThan
            | Symbol::LessThanEqual
            | Symbol::GreaterThan
            | Symbol::GreaterThanEqual
            | Symbol::And
            | Symbol::Or
            | Symbol::Not
            | Symbol::Hash
            | Symbol::TwoColons
            | Symbol::QuestionMark
            | Symbol::ThinArrow => {
                let row = rows.last_mut().expect("the first is never taken out");
                *row += 1;
                if *row > MOST_OPERATORS {
                    return Some(token.start_position().bytes());
                }
            }
            // A name or a closing bracket goes on with what came before, and so does nothing
            // else.
            Symbol::Dot | Symbol::Colon => {}
            _ => *rows.last_mut().expect("the first is never taken out") = 0,
        }
    }
    None
}

/// The first name in `text` that isn't in what the parser made of it, at the latest `at`, where it
/// gave up. One word missing after an `elseif` makes it leave out the whole `if`, from far above.
fn left_out(text: &str, tokens: &[Token], ast: &Ast, at: usize) -> usize {
    struct Starts(HashSet<usize>);
    impl Visitor for Starts {
        fn visit_token(&mut self, token: &Token) {
            self.0.insert(token.start_position().bytes());
        }
    }
    let mut read = Starts(HashSet::new());
    read.visit_ast(ast);
    // Only names count: without one there is nothing to judge. Those of attributes are spaces by now.
    let is_name = |token: &&Token| matches!(token.token_type(), TokenType::Identifier { .. });
    let mut starts = (tokens.iter().filter(is_name))
        .map(|token| token.start_position().bytes())
        .take_while(|start| *start < at)
        .filter(|start| text.as_bytes().get(*start) != Some(&b' '));
    match starts.find(|start| !read.0.contains(start)) {
        Some(start) => start,
        None if tokens.is_empty() => 0,
        None => at,
    }
}

/// Up to where a script can be judged that can't be read at `at`: the beginning of that line, because
/// that is all an answer says of the place. A line that begins with a sign can go on with the one
/// before, such as `(f or g)()`, and then what that one means isn't certain either. Only an
/// attribute's `@` begins something new.
fn readable_until(text: &str, at: usize) -> usize {
    let line_of = |at: usize| text[..at].rfind('\n').map_or(0, |end| end + 1);
    let mut line = line_of(at);
    while line > 0
        && !text[line..]
            .trim_start_matches([' ', '\t', '\r'])
            .starts_with(|c: char| c.is_alphabetic() || ['_', '@'].contains(&c))
    {
        line = line_of(line - 1);
    }
    line
}

/// The names that get a value somewhere after `after`, where the parser gave up. A variable from
/// before can be one of them, so what it holds isn't certain any more.
fn set_after<'a>(text: &'a str, tokens: &[Token], after: usize) -> HashSet<&'a str> {
    let tokens: Vec<&Token> = tokens
        .iter()
        .filter(|token| token.start_position().bytes() >= after && !token.token_type().is_trivia())
        .collect();
    let is_name = |token: &Token| matches!(token.token_type(), TokenType::Identifier { .. });
    let mut found = HashSet::new();
    for (at, token) in tokens.iter().enumerate() {
        let sets = |next: &&Token| {
            [Symbol::Equal, Symbol::Comma]
                .into_iter()
                .any(|symbol| is_symbol(next, symbol))
        };
        let is_function = at > 0 && is_symbol(tokens[at - 1], Symbol::Function);
        if is_name(token) && (is_function || tokens.get(at + 1).is_some_and(sets)) {
            found.insert(&text[token.start_position().bytes()..token.end_position().bytes()]);
        }
    }
    found
}

/// The text with every `@[…]` as spaces, because the parser only knows `@native` and the like.
/// Attributes say nothing about what a script uses.
fn without_attributes(text: &str, tokens: &[Token]) -> String {
    let mut bytes = text.as_bytes().to_vec();
    let mut at = 0;
    while at + 1 < tokens.len() {
        if !is_symbol(&tokens[at], Symbol::AtSign)
            || !is_symbol(&tokens[at + 1], Symbol::LeftBracket)
        {
            at += 1;
            continue;
        }
        let Some(end) =
            (at..tokens.len()).find(|end| is_symbol(&tokens[*end], Symbol::RightBracket))
        else {
            break;
        };
        let span = tokens[at].start_position().bytes()..tokens[end].end_position().bytes();
        for byte in &mut bytes[span] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
        at = end + 1;
    }
    String::from_utf8(bytes).unwrap_or_else(|_| text.to_string())
}

fn is_symbol(token: &Token, wanted: Symbol) -> bool {
    matches!(token.token_type(), TokenType::Symbol { symbol } if *symbol == wanted)
}

/// What an expression says about variables: `yes` when it is true, `no` when it is false.
#[derive(Default)]
struct Facts {
    yes: Vec<(VarId, Span)>,
    no: Vec<(VarId, Span)>,
}

/// An expression that was read.
struct Read {
    id: NodeId,
    facts: Facts,
}

struct Reader<'a> {
    text: &'a str,
    script: Script,
    /// Names that may get another value where the script can't be read.
    maybe_set: HashSet<&'a str>,
    /// The variables that have each name, the innermost last.
    names: HashMap<&'a str, Vec<VarId>>,
    /// The names of the current blocks, in the order they were declared.
    scope: Vec<&'a str>,
    /// How many functions there were so far, and which this is in. The script itself is number 0.
    functions: usize,
    function: usize,
    /// The calls that [`Reader::passes_on`] added for a variable that has the function that calls.
    passed_on: Vec<(NodeId, VarId)>,
}

fn span(token: &TokenReference) -> Span {
    token.token().start_position().bytes()..token.token().end_position().bytes()
}

impl<'a> Reader<'a> {
    fn slice(&self, span: Span) -> &'a str {
        &self.text[span]
    }

    fn push(&mut self, kind: Kind, name: Span, start: usize) -> NodeId {
        self.script.nodes.push(Node { kind, name, start });
        self.script.nodes.len() - 1
    }

    fn plain(&mut self, kind: Kind) -> NodeId {
        self.push(kind, 0..0, 0)
    }

    // Variables.

    fn declare(&mut self, name: &TokenReference, def: Def, annotation: Option<Type>) -> VarId {
        self.declare_as(self.slice(span(name)), def, annotation)
    }

    fn declare_as(&mut self, name: &'a str, def: Def, annotation: Option<Type>) -> VarId {
        let var = self.script.vars.len();
        let mut defs = vec![def];
        let maybe_set = self.maybe_set.contains(name);
        if maybe_set {
            defs.push(Def::Unknown);
        }
        self.script.vars.push(Variable {
            defs,
            annotation,
            is_set_again: maybe_set,
            is_set_elsewhere: maybe_set,
            function: self.function,
            ..Variable::default()
        });
        self.names.entry(name).or_default().push(var);
        self.scope.push(name);
        var
    }

    fn find(&self, name: &str) -> Option<VarId> {
        self.names.get(name)?.last().copied()
    }

    /// Does `inside` in a scope of its own.
    fn scoped<T>(&mut self, inside: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.scope.len();
        let result = inside(self);
        for name in self.scope.split_off(before) {
            self.names.get_mut(name).and_then(Vec::pop);
        }
        result
    }

    // Facts.

    /// From here on, `facts` hold. Gives back what to undo that with.
    fn hold(&mut self, facts: &[(VarId, Span)]) -> Vec<(VarId, Option<usize>)> {
        let mut before = Vec::new();
        for (var, class) in facts {
            let outer = self.script.vars[*var].fact;
            let depth = outer.map_or(1, |outer| self.script.facts[outer].depth + 1);
            if depth > MOST_FACTS {
                continue;
            }
            before.push((*var, outer));
            self.script.vars[*var].fact = Some(self.script.facts.len());
            self.script.facts.push(Fact {
                class: class.clone(),
                outer,
                spoiled: false,
                depth,
            });
        }
        before
    }

    fn let_go(&mut self, before: Vec<(VarId, Option<usize>)>) {
        for (var, fact) in before.into_iter().rev() {
            self.script.vars[var].fact = fact;
        }
    }

    fn holding<T>(&mut self, facts: &[(VarId, Span)], inside: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.hold(facts);
        let result = inside(self);
        self.let_go(before);
        result
    }

    fn assigned(&mut self, var: VarId, def: Def) {
        let variable = &mut self.script.vars[var];
        variable.defs.push(def);
        variable.is_set_again = true;
        variable.is_set_elsewhere |= variable.function != self.function;
        let mut fact = variable.fact;
        while let Some(at) = fact {
            self.script.facts[at].spoiled = true;
            fact = self.script.facts[at].outer;
        }
    }

    // Statements.

    fn block(&mut self, block: &Block) {
        self.scoped(|this| this.statements(block));
    }

    /// The statements of a block, whose scope is the caller's.
    fn statements(&mut self, block: &Block) {
        let mut held = Vec::new();
        for statement in block.stmts() {
            let after = self.statement(statement);
            held.push(self.hold(&after));
        }
        if let Some(LastStmt::Return(last)) = block.last_stmt() {
            for value in last.returns() {
                let id = self.expression(value).id;
                self.script.returned.push(id);
            }
        }
        for before in held.into_iter().rev() {
            self.let_go(before);
        }
    }

    /// Reads a statement and says what holds after it.
    fn statement(&mut self, statement: &Stmt) -> Vec<(VarId, Span)> {
        match statement {
            Stmt::Assignment(assignment) => {
                let values = self.values(assignment.expressions());
                for (at, target) in assignment.variables().iter().enumerate() {
                    self.assign(target, nth(&values, at));
                }
            }
            Stmt::CompoundAssignment(assignment) => {
                self.expression(assignment.rhs());
                self.assign(assignment.lhs(), Def::Unknown);
            }
            Stmt::Do(inner) => self.block(inner.block()),
            Stmt::FunctionCall(call) => {
                let read = self.chain(call.prefix(), call.suffixes());
                // `assert(x:IsA("Widget"))`
                if let Kind::Call { callee, .. } = &self.script.nodes[read.id].kind
                    && self.is_global(*callee, "assert")
                {
                    return read.facts.yes;
                }
            }
            Stmt::FunctionDeclaration(declared) => self.declared_function(declared),
            Stmt::GenericFor(inner) => {
                let over = self.loop_over(inner.expressions());
                let types: Vec<_> = inner
                    .type_specifiers()
                    .map(|t| self.annotation(t))
                    .collect();
                self.scoped(|this| {
                    for (at, (name, of)) in inner.names().iter().zip(types).enumerate() {
                        let def = match over {
                            Some(over) if at == 0 => Def::Index(over),
                            Some(over) if at == 1 => Def::Item(over),
                            _ => Def::Unknown,
                        };
                        this.declare(name, def, of);
                    }
                    this.block(inner.block());
                });
            }
            Stmt::NumericFor(inner) => {
                self.expression(inner.start());
                self.expression(inner.end());
                if let Some(step) = inner.step() {
                    self.expression(step);
                }
                let number = self.plain(Kind::Plain);
                self.scoped(|this| {
                    this.declare(inner.index_variable(), Def::Value(number), None);
                    this.block(inner.block());
                });
            }
            Stmt::If(inner) => return self.if_statement(inner),
            Stmt::LocalAssignment(local) => {
                self.locals(local.names(), local.type_specifiers(), local.expressions());
            }
            Stmt::ExportedLocalAssignment(exported) => {
                let local = exported.local_assignment();
                self.locals(local.names(), local.type_specifiers(), local.expressions());
            }
            Stmt::ConstAssignment(local) => {
                self.locals(local.names(), local.type_specifiers(), local.expressions());
            }
            Stmt::ExportedConstAssignment(exported) => {
                let local = exported.const_assignment();
                self.locals(local.names(), local.type_specifiers(), local.expressions());
            }
            Stmt::LocalFunction(function) => {
                self.declare(function.name(), Def::Unknown, None);
                self.function(function.body(), &[]);
            }
            Stmt::ConstFunction(function) => {
                self.declare(function.name(), Def::Unknown, None);
                self.function(function.body(), &[]);
            }
            Stmt::ExportedFunction(function) => {
                self.declare(function.name(), Def::Unknown, None);
                self.function(function.body(), &[]);
            }
            Stmt::Repeat(inner) => self.scoped(|this| {
                // What `until` sees includes the block's own variables.
                this.statements(inner.block());
                this.expression(inner.until());
            }),
            Stmt::While(inner) => self.scoped(|this| {
                let facts = this.condition(inner.condition(), inner.binding());
                this.holding(&facts.yes, |this| this.block(inner.block()));
            }),
            Stmt::TypeDeclaration(declared) => {
                self.type_declaration(declared);
            }
            Stmt::ExportedTypeDeclaration(declared) => {
                self.type_declaration(declared.type_declaration());
            }
            // A type function runs in the type checker, where none of Roblox's API is.
            Stmt::TypeFunction(declared) => {
                let name = self.slice(span(declared.function_name()));
                self.script.own_types.insert(name.into());
            }
            Stmt::ExportedTypeFunction(declared) => {
                let name = self.slice(span(declared.type_function().function_name()));
                self.script.own_types.insert(name.into());
            }
            _ => {}
        }
        Vec::new()
    }

    /// The condition of an `if` or a `while`, with the variable it may declare.
    fn condition(&mut self, condition: &Expression, binding: Option<&ConditionBinding>) -> Facts {
        let of = binding.map(|binding| self.annotation(binding.type_specifier()));
        let read = self.expression(condition);
        if let Some(binding) = binding {
            self.declare(binding.name(), Def::Value(read.id), of.flatten());
        }
        read.facts
    }

    fn if_statement(&mut self, inner: &full_moon::ast::If) -> Vec<(VarId, Span)> {
        let first = self.scoped(|this| {
            let facts = this.condition(inner.condition(), inner.binding());
            this.holding(&facts.yes, |this| this.block(inner.block()));
            facts
        });
        let mut held = vec![self.hold(&first.no)];
        for other in inner.else_if().into_iter().flatten() {
            let facts = self.scoped(|this| {
                let facts = this.condition(other.condition(), other.binding());
                this.holding(&facts.yes, |this| this.block(other.block()));
                facts
            });
            held.push(self.hold(&facts.no));
        }
        if let Some(block) = inner.else_block() {
            self.block(block);
        }
        for before in held.into_iter().rev() {
            self.let_go(before);
        }
        let alone = inner.else_if().is_none() && inner.else_block().is_none();
        if alone && self.leaves(inner.block()) {
            return first.no;
        }
        Vec::new()
    }

    /// Whether nothing after `block` runs once it has: it ends in `return`, `break`, `continue`
    /// or `error(…)`.
    fn leaves(&self, block: &Block) -> bool {
        if block.last_stmt().is_some() {
            return true;
        }
        let Some(Stmt::FunctionCall(call)) = block.stmts().last() else {
            return false;
        };
        let is_error =
            matches!(call.prefix(), Prefix::Name(name) if self.slice(span(name)) == "error");
        is_error && call.suffixes().count() == 1 && self.find("error").is_none()
    }

    fn locals<'t>(
        &mut self,
        names: &Punctuated<TokenReference>,
        types: impl Iterator<Item = Option<&'t TypeSpecifier>>,
        values: &Punctuated<Expression>,
    ) {
        let values = self.values(values);
        let types: Vec<_> = types.map(|of| self.annotation(of)).collect();
        let types = types.into_iter().chain(std::iter::repeat(None));
        for (at, (name, of)) in names.iter().zip(types).enumerate() {
            self.declare(name, nth(&values, at), of);
        }
    }

    fn values(&mut self, values: &Punctuated<Expression>) -> Vec<NodeId> {
        values
            .iter()
            .map(|value| self.expression(value).id)
            .collect()
    }

    fn assign(&mut self, target: &Target, def: Def) {
        let id = match target {
            Target::Name(name) => {
                let at = span(name);
                match self.find(self.slice(at.clone())) {
                    Some(var) => self.assigned(var, def),
                    None => {
                        self.script.own_globals.insert(self.slice(at).into());
                    }
                }
                return;
            }
            Target::Expression(target) => self.chain(target.prefix(), target.suffixes()).id,
            _ => return,
        };
        if let Def::Value(value) = def {
            self.script.written.insert(id, value);
            self.script.stored.push(value);
        }
        self.is_set(id);
    }

    fn is_set(&mut self, id: NodeId) {
        let name = match &self.script.nodes[id].kind {
            Kind::Member { .. } => Some(self.script.nodes[id].name.clone()),
            Kind::Element { key, .. } => match &self.script.nodes[*key].kind {
                Kind::Text(text) => text.clone(),
                _ => None,
            },
            _ => return,
        };
        if let Some(name) = name {
            let name = self.slice(name).to_string();
            self.script.own_fields.insert(name);
        }
        if let Kind::Member { usage, .. } | Kind::Element { usage, .. } =
            &mut self.script.nodes[id].kind
        {
            *usage = Use::Set;
        }
    }

    /// `function a.b:c() end`
    fn declared_function(&mut self, declared: &full_moon::ast::FunctionDeclaration) {
        let names: Vec<&TokenReference> = declared.name().names().iter().collect();
        let Some((first, rest)) = names.split_first() else {
            return;
        };
        let method = declared.name().method_name();
        if rest.is_empty() && method.is_none() {
            let name = self.slice(span(first));
            match self.find(name) {
                Some(var) => self.assigned(var, Def::Unknown),
                None => {
                    self.script.own_globals.insert(name.into());
                }
            }
            return self.function(declared.body(), &[]);
        }
        let start = span(first).start;
        let mut on = self.name(first);
        let mut owner = on;
        for name in rest.iter().copied().chain(method) {
            owner = on;
            let kind = Kind::Member {
                on,
                sign: '.',
                usage: Use::Read,
            };
            on = self.push(kind, span(name), start);
        }
        self.is_set(on);
        self.scoped(|this| {
            if method.is_some() {
                this.declare_as("self", Def::Itself(owner), None);
            }
            this.function(declared.body(), &[Def::Itself(owner)]);
        });
    }

    /// What a `for … in` loop goes over, if that says what it gives.
    fn loop_over(&mut self, expressions: &Punctuated<Expression>) -> Option<NodeId> {
        let ids = self.values(expressions);
        let first = *ids.first()?;
        if self.is_global(first, "next") {
            return ids.get(1).copied();
        }
        if let Kind::Call { callee, args } = &self.script.nodes[first].kind
            && (self.is_global(*callee, "pairs") || self.is_global(*callee, "ipairs"))
        {
            return args.first().copied();
        }
        Some(first)
    }

    fn is_global(&self, id: NodeId, name: &str) -> bool {
        let node = &self.script.nodes[id];
        matches!(node.kind, Kind::Global) && self.slice(node.name.clone()) == name
    }

    // Functions.

    /// A function's parameters and body. `given` says what its first parameters are, where the
    /// place it is in does; a first `self` in `function a.b(self)` is one of those.
    fn function(&mut self, body: &FunctionBody, given: &[Def]) {
        self.generics(body.generics());
        let types: Vec<_> = body
            .type_specifiers()
            .map(|of| self.annotation(of))
            .collect();
        self.annotation(body.return_type());
        let types = types.into_iter().chain(std::iter::repeat(None));
        self.functions += 1;
        let around = std::mem::replace(&mut self.function, self.functions);
        self.scoped(|this| {
            for (at, (parameter, of)) in body.parameters().iter().zip(types).enumerate() {
                let Parameter::Name(name) = parameter else {
                    continue;
                };
                let def = match given.get(at) {
                    Some(Def::Event(event, number)) => Def::Event(*event, *number),
                    Some(Def::Itself(owner)) if this.slice(span(name)) == "self" => {
                        Def::Itself(*owner)
                    }
                    _ => Def::Unknown,
                };
                this.declare(name, def, of);
            }
            this.block(body.block());
        });
        self.function = around;
    }

    // Expressions.

    fn expression(&mut self, expression: &Expression) -> Read {
        let facts = Facts::default;
        let id = match expression {
            Expression::BinaryOperator { .. } => return self.binary(expression),
            Expression::Parentheses { expression, .. } => return self.expression(expression),
            Expression::UnaryOperator { unop, expression } => {
                let read = self.expression(expression);
                match unop {
                    UnOp::Not(_) => {
                        return Read {
                            id: self.plain(Kind::Plain),
                            facts: Facts {
                                yes: read.facts.no,
                                no: read.facts.yes,
                            },
                        };
                    }
                    UnOp::Minus(_) => self.plain(Kind::Minus(read.id)),
                    _ => self.plain(Kind::Plain),
                }
            }
            Expression::Function(function) => {
                self.function(function.body(), &[]);
                self.plain(Kind::Plain)
            }
            Expression::FunctionCall(call) => return self.chain(call.prefix(), call.suffixes()),
            Expression::IfExpression(inner) => {
                let mut results = Vec::new();
                let first = self.scoped(|this| {
                    let facts = this.condition(inner.condition(), inner.binding());
                    let result =
                        this.holding(&facts.yes, |this| this.expression(inner.if_expression()).id);
                    results.push(result);
                    facts
                });
                let mut held = vec![self.hold(&first.no)];
                for other in inner.else_if_expressions().into_iter().flatten() {
                    let facts = self.scoped(|this| {
                        let facts = this.condition(other.condition(), other.binding());
                        let result =
                            this.holding(&facts.yes, |this| this.expression(other.expression()).id);
                        results.push(result);
                        facts
                    });
                    held.push(self.hold(&facts.no));
                }
                results.push(self.expression(inner.else_expression()).id);
                for before in held.into_iter().rev() {
                    self.let_go(before);
                }
                self.plain(Kind::OneOf(results))
            }
            Expression::InterpolatedString(inner) => {
                for value in inner.expressions() {
                    self.expression(value);
                }
                let last = inner.last_string();
                let whole = matches!(
                    last.token_type(),
                    TokenType::InterpolatedString {
                        kind: InterpolatedStringKind::Simple,
                        ..
                    }
                );
                let text = whole.then(|| self.inside(last)).flatten();
                let end = span(last).end;
                let first = inner.segments().next();
                let start = first.map_or(span(last).start, |first| span(&first.literal).start);
                self.push(Kind::Text(text), start..end, start)
            }
            Expression::TableConstructor(table) => self.table(table),
            Expression::Number(number) => {
                let at = span(number);
                self.push(Kind::Plain, at.clone(), at.start)
            }
            Expression::String(text) => self.text(text),
            Expression::Symbol(symbol) => match symbol.token_type() {
                TokenType::Symbol {
                    symbol: Symbol::Nil,
                } => self.plain(Kind::Nil),
                TokenType::Symbol {
                    symbol: Symbol::True | Symbol::False,
                } => self.plain(Kind::Plain),
                _ => self.plain(Kind::Unknown),
            },
            Expression::TypeAssertion {
                expression,
                type_assertion,
            } => {
                let id = self.expression(expression).id;
                self.script.stored.push(id);
                let of = self.type_info(type_assertion.cast_to());
                self.plain(Kind::Cast(id, of))
            }
            Expression::Var(Target::Name(name)) => self.name(name),
            Expression::Var(Target::Expression(inner)) => {
                return self.chain(inner.prefix(), inner.suffixes());
            }
            _ => self.plain(Kind::Unknown),
        };
        Read { id, facts: facts() }
    }

    /// A row of operators, from the left, without going a level deeper for each.
    fn binary(&mut self, expression: &Expression) -> Read {
        let mut row = Vec::new();
        let mut first = expression;
        while let Expression::BinaryOperator { lhs, binop, rhs } = first {
            row.push((binop, rhs));
            first = lhs;
        }
        let mut left = self.expression(first);
        for (binop, right) in row.into_iter().rev() {
            let operator = match binop {
                BinOp::And(_) => Operator::And,
                BinOp::Or(_) => Operator::Or,
                BinOp::TwoDots(_) => Operator::Join,
                BinOp::Plus(_) => Operator::Math("+"),
                BinOp::Minus(_) => Operator::Math("-"),
                BinOp::Star(_) => Operator::Math("*"),
                BinOp::Slash(_) => Operator::Math("/"),
                BinOp::DoubleSlash(_) => Operator::Math("//"),
                BinOp::Percent(_) => Operator::Math("%"),
                BinOp::Caret(_) => Operator::Math("^"),
                _ => Operator::Compare,
            };
            let held = match operator {
                Operator::And => &left.facts.yes[..],
                Operator::Or => &left.facts.no[..],
                _ => &[],
            };
            let right = self.holding(held, |this| this.expression(right));
            let id = self.plain(Kind::Binary {
                operator,
                left: left.id,
                right: right.id,
            });
            let both = |mut a: Vec<_>, b: Vec<_>| {
                a.extend(b);
                a.truncate(MOST_FACTS);
                a
            };
            let facts = match operator {
                Operator::And => Facts {
                    yes: both(left.facts.yes, right.facts.yes),
                    no: Vec::new(),
                },
                Operator::Or => Facts {
                    yes: Vec::new(),
                    no: both(left.facts.no, right.facts.no),
                },
                _ => Facts::default(),
            };
            left = Read { id, facts };
        }
        left
    }

    fn name(&mut self, name: &TokenReference) -> NodeId {
        let at = span(name);
        let kind = match self.find(self.slice(at.clone())) {
            Some(var) => {
                let variable = &mut self.script.vars[var];
                let elsewhere = variable.function != self.function;
                variable.is_used_elsewhere |= elsewhere;
                Kind::Local {
                    var,
                    fact: variable.fact,
                    elsewhere,
                }
            }
            None => Kind::Global,
        };
        let start = at.start;
        self.push(kind, at, start)
    }

    fn text(&mut self, text: &TokenReference) -> NodeId {
        let inside = self.inside(text);
        self.push(Kind::Text(inside), span(text), span(text).start)
    }

    /// What is between a text's quotes, unless it has escapes: those would have to be worked out.
    fn inside(&self, text: &TokenReference) -> Option<Span> {
        let (literal, long) = match text.token_type() {
            TokenType::StringLiteral {
                literal,
                quote_type,
                ..
            } => (
                literal,
                *quote_type == full_moon::tokenizer::StringLiteralQuoteType::Brackets,
            ),
            TokenType::InterpolatedString { literal, .. } => (literal, false),
            _ => return None,
        };
        if !long && literal.contains('\\') {
            return None;
        }
        let whole = span(text);
        let start = whole.start + self.slice(whole.clone()).find(literal.as_str())?;
        Some(start..start + literal.len())
    }

    fn table(&mut self, table: &full_moon::ast::TableConstructor) -> NodeId {
        let mut values = Vec::new();
        let mut without_key = 0;
        for field in table.fields() {
            let (key, value): (Key, &Expression) = match field {
                Field::ExpressionKey { key, value, .. } => {
                    (Key::Of(self.expression(key).id), value)
                }
                Field::NameKey { key, value, .. } => {
                    let name = self.slice(span(key)).to_string();
                    self.script.own_fields.insert(name);
                    (Key::Name(span(key)), value)
                }
                Field::NoKey(value) => {
                    without_key += 1;
                    (Key::Number(without_key), value)
                }
                _ => continue,
            };
            let id = self.expression(value).id;
            self.script.stored.push(id);
            values.push((key, id));
        }
        self.plain(Kind::Table(values))
    }

    /// `a.b:c(d)[e]`
    fn chain<'s>(&mut self, prefix: &Prefix, suffixes: impl Iterator<Item = &'s Suffix>) -> Read {
        let start = match prefix {
            Prefix::Name(name) => span(name).start,
            Prefix::Expression(inner) => match &**inner {
                Expression::Parentheses { contained, .. } => span(contained.tokens().0).start,
                _ => 0,
            },
            _ => 0,
        };
        let first = match prefix {
            Prefix::Name(name) => Read {
                id: self.name(name),
                facts: Facts::default(),
            },
            Prefix::Expression(inner) => self.expression(inner),
            _ => Read {
                id: self.plain(Kind::Unknown),
                facts: Facts::default(),
            },
        };
        let mut id = first.id;
        let mut facts = first.facts;
        for suffix in suffixes {
            let mut found = Facts::default();
            match suffix {
                Suffix::Index(Index::Dot { name, .. }) => {
                    let kind = Kind::Member {
                        on: id,
                        sign: '.',
                        usage: Use::Read,
                    };
                    id = self.push(kind, span(name), start);
                }
                Suffix::Index(Index::Brackets {
                    brackets,
                    expression,
                }) => {
                    let key = self.expression(expression).id;
                    let (open, close) = brackets.tokens();
                    // In a broken script the closing one can be missing, and then it is nowhere.
                    let from = span(open).end;
                    let inside = from..span(close).start.max(from);
                    let text = self.slice(inside.clone());
                    let from = inside.start + text.len() - text.trim_start().len();
                    let name = from..from + text.trim().len();
                    let kind = Kind::Element {
                        on: id,
                        key,
                        usage: Use::Read,
                    };
                    id = self.push(kind, name, start);
                }
                Suffix::Call(Call::AnonymousCall(args)) => {
                    if let Kind::Member { usage, .. } | Kind::Element { usage, .. } =
                        &mut self.script.nodes[id].kind
                    {
                        *usage = Use::Called;
                    }
                    let asserts = self.is_global(id, "assert");
                    let (args, first) = self.arguments(args, None);
                    self.metatable(id, &args);
                    if asserts {
                        found.yes = first.yes;
                    }
                    self.passes_on(id, &args, start);
                    id = self.push(Kind::Call { callee: id, args }, 0..0, start);
                }
                Suffix::Call(Call::MethodCall(call)) => {
                    let on = id;
                    let name = span(call.name());
                    let kind = Kind::Member {
                        on,
                        sign: ':',
                        usage: Use::Called,
                    };
                    let callee = self.push(kind, name.clone(), start);
                    // Studio takes some of these with a small first letter too.
                    let called = self.slice(name.clone());
                    let connects = [
                        "Connect",
                        "connect",
                        "Once",
                        "ConnectParallel",
                        "connectParallel",
                    ]
                    .contains(&called);
                    let (args, _) = self.arguments(call.args(), connects.then_some(on));
                    if ["IsA", "isA"].contains(&self.slice(name))
                        && let Kind::Local { var, .. } = self.script.nodes[on].kind
                        && let Some(Kind::Text(Some(class))) =
                            args.first().map(|arg| &self.script.nodes[*arg].kind)
                    {
                        found.yes.push((var, class.clone()));
                    }
                    id = self.push(Kind::Call { callee, args }, 0..0, start);
                }
                // `f<<Widget>>(…)`
                Suffix::TypeInstantiation(types) => {
                    for of in types.types() {
                        self.type_info(of);
                    }
                    continue;
                }
                _ => continue,
            }
            facts = found;
        }
        Read { id, facts }
    }

    /// A call's arguments, and what the first one says when it is true. `event` is what a function
    /// among them is connected to.
    fn arguments(&mut self, args: &FunctionArgs, event: Option<NodeId>) -> (Vec<NodeId>, Facts) {
        match args {
            FunctionArgs::Parentheses { arguments, .. } => {
                let mut ids = Vec::new();
                let mut first = Facts::default();
                for (at, argument) in arguments.iter().enumerate() {
                    if let (Some(event), Expression::Function(function)) = (event, argument) {
                        let many = function.body().parameters().len();
                        let given: Vec<Def> = (0..many).map(|at| Def::Event(event, at)).collect();
                        self.function(function.body(), &given);
                        ids.push(self.plain(Kind::Plain));
                        continue;
                    }
                    let read = self.expression(argument);
                    ids.push(read.id);
                    if at == 0 {
                        first = read.facts;
                    }
                }
                (ids, first)
            }
            FunctionArgs::String(text) => (vec![self.text(text)], Facts::default()),
            FunctionArgs::TableConstructor(table) => (vec![self.table(table)], Facts::default()),
            _ => (Vec::new(), Facts::default()),
        }
    }

    /// Adds the call that `pcall(f, …)` and its like make.
    fn passes_on(&mut self, callee: NodeId, args: &[NodeId], start: usize) {
        let nodes = &self.script.nodes;
        // `local pcall = pcall`
        let (callee, through) = match nodes[callee].kind {
            Kind::Local { var, .. } => match self.script.vars[var].defs[..] {
                [Def::Value(of)] => (of, Some(var)),
                _ => return,
            },
            _ => (callee, None),
        };
        let library = match nodes[callee].kind {
            Kind::Global => "",
            Kind::Member { on, sign: '.', .. } if self.is_global(on, "task") => "task",
            _ => return,
        };
        let name = self.slice(nodes[callee].name.clone());
        let known = (PASS_ON.iter()).find(|known| (known.0, known.1) == (library, name));
        let Some((_, _, function, first)) = known else {
            return;
        };
        let Some(&function) = args.get(*function) else {
            return;
        };
        match &mut self.script.nodes[function].kind {
            Kind::Member { usage, .. } | Kind::Element { usage, .. } => *usage = Use::Called,
            Kind::Global | Kind::Local { .. } => {}
            _ => return,
        }
        let args = args.get(*first..).unwrap_or_default().to_vec();
        let call = Kind::Call {
            callee: function,
            args,
        };
        let id = self.push(call, 0..0, start);
        if let Some(var) = through {
            self.passed_on.push((id, var));
        }
    }

    /// Remembers that a variable is given to `setmetatable`.
    fn metatable(&mut self, callee: NodeId, args: &[NodeId]) {
        if self.is_global(callee, "setmetatable")
            && let Some(first) = args.first()
            && let Kind::Local { var, .. } = self.script.nodes[*first].kind
        {
            self.script.vars[var].has_metatable = true;
        }
    }

    // Types.

    fn annotation(&mut self, of: Option<&TypeSpecifier>) -> Option<Type> {
        of.map(|of| self.type_info(of.type_info()))
    }

    fn type_declaration(&mut self, declared: &full_moon::ast::luau::TypeDeclaration) {
        let name = self.slice(span(declared.type_name()));
        self.script.own_types.insert(name.into());
        self.generics(declared.generics());
        self.type_info(declared.type_definition());
    }

    fn generics(&mut self, generics: Option<&GenericDeclaration>) {
        for generic in generics.into_iter().flat_map(|all| all.generics()) {
            let (GenericParameterInfo::Name(name) | GenericParameterInfo::Variadic { name, .. }) =
                generic.parameter()
            else {
                continue;
            };
            let name = self.slice(span(name));
            self.script.own_types.insert(name.into());
            if let Some(default) = generic.default_type() {
                self.type_info(default);
            }
        }
    }

    fn type_name(&mut self, name: &TokenReference, of_enum: bool) -> Span {
        let name = span(name);
        self.script.type_names.push(TypeName {
            name: name.clone(),
            of_enum,
        });
        name
    }

    fn type_info(&mut self, of: &TypeInfo) -> Type {
        match of {
            TypeInfo::Basic(name) => {
                if matches!(name.token_type(), TokenType::Identifier { .. }) {
                    return Type::Named(self.type_name(name, false));
                }
            }
            TypeInfo::Array { type_info, .. } => {
                return Type::List(Box::new(self.type_info(type_info)));
            }
            TypeInfo::Optional { base, .. } => return self.type_info(base),
            TypeInfo::Tuple { types, .. } => {
                let all: Vec<Type> = types.iter().map(|of| self.type_info(of)).collect();
                if let [one] = all.as_slice() {
                    return one.clone();
                }
            }
            TypeInfo::Union(union) => {
                let is_nil = |of: &TypeInfo| matches!(of, TypeInfo::Basic(name) if is_symbol(name.token(), Symbol::Nil));
                let some = union.types().iter().filter(|of| !is_nil(of));
                let all: Vec<Type> = some.map(|of| self.type_info(of)).collect();
                if let [one] = all.as_slice() {
                    return one.clone();
                }
            }
            TypeInfo::Intersection(all) => {
                for of in all.types() {
                    self.type_info(of);
                }
            }
            TypeInfo::Callback {
                generics,
                arguments,
                return_type,
                ..
            } => {
                self.generics(generics.as_ref());
                for argument in arguments {
                    self.type_info(argument.type_info());
                }
                self.type_info(return_type);
            }
            TypeInfo::Generic { base, generics, .. } => {
                self.type_name(base, false);
                for of in generics {
                    self.type_info(of);
                }
            }
            TypeInfo::Module {
                module, type_info, ..
            } => {
                // `Enum` as a type is Roblox's, unless a variable has that name.
                let of_enum = self.slice(span(module)) == "Enum" && self.find("Enum").is_none();
                match &**type_info {
                    IndexedTypeInfo::Basic(name) if of_enum => {
                        return Type::Enum(self.type_name(name, true));
                    }
                    IndexedTypeInfo::Generic { generics, .. } => {
                        for of in generics {
                            self.type_info(of);
                        }
                    }
                    _ => {}
                }
            }
            TypeInfo::Table { fields, .. } => {
                for field in fields {
                    if let TypeFieldKey::IndexSignature { inner, .. } = field.key() {
                        self.type_info(inner);
                    }
                    self.type_info(field.value());
                }
            }
            TypeInfo::Typeof { inner, .. } => return Type::Of(self.expression(inner).id),
            TypeInfo::Variadic { type_info, .. } => {
                self.type_info(type_info);
            }
            _ => {}
        }
        Type::Any
    }
}

/// Where the variable number `at` on the left gets its value from.
fn nth(values: &[NodeId], at: usize) -> Def {
    match values.get(at) {
        Some(value) => Def::Value(*value),
        // The last value can be a call that gives several.
        None if values.is_empty() => Def::Nil,
        None => Def::Unknown,
    }
}
