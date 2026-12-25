//! What the parser makes of a file. Every value and every variable has an id, so the checker can note things about it.

use crate::source::Span;

pub type Id = u32;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug, Default)]
pub struct File {
    pub usings: Vec<Using>,
    pub namespace: Option<Name>,
    /// The class whose members sit directly in the file.
    pub main: Option<Class>,
    /// The classes, interfaces and enums with braces.
    pub small: Vec<Small>,
    /// How many ids were given out.
    pub ids: Id,
}

#[derive(Clone, Debug)]
pub struct Using {
    /// `Game.Map`, or the new name in `using Tank = "res://Tank.gd";`
    pub name: Name,
    pub file: Option<Name>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Small {
    Class(Class),
    Enum(Enum),
}

#[derive(Clone, Debug, Default)]
pub struct Class {
    pub name: Name,
    pub is_interface: bool,
    pub is_abstract: bool,
    pub is_private: bool,
    pub tags: Vec<Tag>,
    /// The class it is built on and the interfaces, in the order written.
    pub bases: Vec<TypeRef>,
    pub members: Vec<Member>,
    /// The `///` lines above it.
    pub doc: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Tag {
    pub name: Name,
    pub arguments: Vec<Argument>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    #[default]
    Public,
    Protected,
    Private,
}

#[derive(Clone, Debug, Default)]
pub struct Modifiers {
    pub access: Access,
    pub is_static: bool,
    pub is_const: bool,
    pub is_readonly: bool,
    pub is_late: bool,
    pub is_override: bool,
    pub is_abstract: bool,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub modifiers: Modifiers,
    pub tags: Vec<Tag>,
    pub kind: MemberKind,
    /// The `///` lines above it.
    pub doc: String,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum MemberKind {
    Field(Field),
    Function(Function),
    /// `Item(string name) : base(name) { }`
    Constructor {
        function: Function,
        base: Option<Vec<Argument>>,
    },
    Signal {
        name: Name,
        parameters: Vec<Parameter>,
    },
    Enum(Enum),
    State(State),
    When(When),
    /// `after` or `every`, directly in the class
    Timed(Statement),
}

#[derive(Clone, Debug)]
pub struct Field {
    pub id: Id,
    pub ty: TypeRef,
    pub name: Name,
    pub value: Option<Value>,
    pub stays: Option<Box<Stays>>,
    pub get: Option<Body>,
    pub set: Option<Setter>,
}

#[derive(Clone, Debug)]
pub struct Setter {
    /// The id of `value`
    pub id: Id,
    pub body: Body,
}

#[derive(Clone, Debug)]
pub struct Stays {
    pub low: Value,
    pub high: Value,
}

#[derive(Clone, Debug)]
pub struct Function {
    /// `None` for `void`
    pub ty: Option<TypeRef>,
    pub name: Name,
    pub parameters: Vec<Parameter>,
    pub body: Option<Body>,
}

#[derive(Clone, Debug)]
pub struct Parameter {
    pub id: Id,
    pub ty: TypeRef,
    pub name: Name,
    pub default: Option<Value>,
}

#[derive(Clone, Debug)]
pub enum Body {
    Block(Block),
    /// `=> value` or `=> action`
    Line(Box<Statement>),
}

#[derive(Clone, Debug, Default)]
pub struct Block {
    pub statements: Vec<Statement>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Enum {
    pub name: Name,
    pub values: Vec<(Name, Option<Value>)>,
    pub is_private: bool,
}

#[derive(Clone, Debug)]
pub struct State {
    pub name: Name,
    pub is_override: bool,
    pub members: Vec<Member>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct When {
    /// `$Door.opened`: a member of a node, a field or this class.
    pub source: Value,
    /// Their ids are used once the signal gave them a type.
    pub names: Vec<(Id, Name)>,
    pub body: Body,
}

#[derive(Clone, Debug)]
pub struct TypeRef {
    pub kind: TypeKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    /// `Game.Item`, `Dictionary<string, int>`
    Path(Vec<Name>, Vec<TypeRef>),
    List(Box<TypeRef>),
    Nullable(Box<TypeRef>),
    /// Half-written code
    Missing,
}

#[derive(Clone, Debug)]
pub struct Statement {
    pub kind: StatementKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StatementKind {
    Block(Block),
    Variable(Box<Variable>),
    If {
        condition: Value,
        then: Box<Statement>,
        otherwise: Option<Box<Statement>>,
    },
    While {
        condition: Value,
        body: Box<Statement>,
    },
    For {
        variables: Vec<Parameter>,
        list: Value,
        body: Box<Statement>,
    },
    Switch {
        value: Value,
        arms: Vec<Arm>,
    },
    Return(Option<Value>),
    /// `return burn();` in a `void` function, when what follows isn't just a value
    ReturnAfter(Box<Statement>),
    Break,
    Continue,
    Go(Name),
    After {
        time: Value,
        body: Box<Statement>,
    },
    Every {
        time: Value,
        body: Box<Statement>,
    },
    Tween(Box<Tween>),
    Cooldown {
        time: Value,
        otherwise: Option<Box<Statement>>,
    },
    Check(Value),
    Assign {
        target: Value,
        operator: Option<Operator>,
        value: Value,
    },
    /// `x++` and `x--`
    Step {
        target: Value,
        up: bool,
    },
    Value(Value),
    /// Half-written code
    Missing,
}

#[derive(Clone, Debug)]
pub struct Variable {
    pub id: Id,
    pub is_const: bool,
    /// `None` for `var`
    pub ty: Option<TypeRef>,
    pub name: Name,
    pub value: Option<Value>,
    pub stays: Option<Box<Stays>>,
    /// What comes after `else`
    pub otherwise: Option<Box<Statement>>,
}

#[derive(Clone, Debug)]
pub struct Arm {
    /// Empty for `default`
    pub patterns: Vec<Value>,
    pub body: Statement,
}

#[derive(Clone, Debug)]
pub struct Tween {
    pub target: Value,
    pub to: Value,
    pub time: Value,
    pub with: Option<Name>,
}

#[derive(Clone, Debug)]
pub struct Value {
    pub id: Id,
    pub kind: ValueKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ValueKind {
    Int(i64),
    Float(f64),
    Seconds(f64),
    Degrees(f64),
    Text(String),
    Filled(Vec<FilledPiece>),
    Bool(bool),
    Null,
    This,
    Base,
    Name(String),
    /// `$HUD/Timer`, or `%Start` when `unique`
    Node {
        path: String,
        unique: bool,
    },
    /// `safe` for `?.`
    Member {
        target: Box<Value>,
        name: Name,
        safe: bool,
    },
    Call {
        function: Box<Value>,
        arguments: Vec<Argument>,
    },
    Index {
        target: Box<Value>,
        index: Box<Value>,
    },
    Prefix {
        operator: Operator,
        value: Box<Value>,
    },
    Binary {
        operator: Operator,
        left: Box<Value>,
        right: Box<Value>,
    },
    In {
        not: bool,
        item: Box<Value>,
        list: Box<Value>,
    },
    Is {
        value: Box<Value>,
        not: bool,
        ty: TypeRef,
    },
    As {
        value: Box<Value>,
        ty: TypeRef,
    },
    Choice {
        condition: Box<Value>,
        yes: Box<Value>,
        no: Box<Value>,
    },
    Fallback {
        value: Box<Value>,
        otherwise: Box<Value>,
    },
    Await(Box<Value>),
    AwaitTween(Box<Tween>),
    List(Vec<Value>),
    Dictionary(Vec<(Value, Value)>),
    New {
        ty: TypeRef,
        arguments: Vec<Argument>,
        fields: Vec<(Name, Value)>,
    },
    Lambda {
        parameters: Vec<(Id, Name)>,
        /// The types written before the names. Only where nothing else says what is sent.
        types: Vec<Option<TypeRef>>,
        body: Box<Body>,
    },
    /// Arms with no patterns are the `default`.
    Switch {
        value: Box<Value>,
        arms: Vec<(Vec<Value>, Value)>,
    },
    /// `(value)`: kept, because it changes how `5 / 2` in `int(5 / 2)` and `every (x)` are read
    Group(Box<Value>),
    /// Half-written code
    Missing,
}

#[derive(Clone, Debug)]
pub enum FilledPiece {
    Text(String),
    Value { value: Value, format: Option<String> },
}

#[derive(Clone, Debug)]
pub struct Argument {
    pub name: Option<Name>,
    pub value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    And,
    Or,
    Not,
    Negative,
    BitAnd,
    BitOr,
    BitXor,
    BitNot,
    ShiftLeft,
    ShiftRight,
}

impl Operator {
    /// As written in Ember, and in GDScript too.
    pub fn text(self) -> &'static str {
        use Operator::*;
        match self {
            Add => "+",
            Subtract | Negative => "-",
            Multiply => "*",
            Divide => "/",
            Remainder => "%",
            Equal => "==",
            NotEqual => "!=",
            Less => "<",
            LessEqual => "<=",
            Greater => ">",
            GreaterEqual => ">=",
            And => "and",
            Or => "or",
            Not => "not",
            BitAnd => "&",
            BitOr => "|",
            BitXor => "^",
            BitNot => "~",
            ShiftLeft => "<<",
            ShiftRight => ">>",
        }
    }

    pub fn is_comparison(self) -> bool {
        use Operator::*;
        matches!(self, Equal | NotEqual | Less | LessEqual | Greater | GreaterEqual)
    }
}

impl Value {
    /// The value inside any brackets.
    pub fn inner(&self) -> &Value {
        match &self.kind {
            ValueKind::Group(value) => value.inner(),
            _ => self,
        }
    }
}
