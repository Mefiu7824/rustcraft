//! Instrukcje maszyny stosowej (`Op`) i prototypy funkcji (`Prototype`) dla bajtkodu Lua 5.4.
//! Każda instrukcja zawiera minimalną liczbę operandów, gwarantując szybkie i deterministyczne krokowanie z `fuel`.

/// Stała w puli stałych prototypu funkcji Lua.
#[derive(Clone, Debug, PartialEq)]
pub enum ConstVal {
    Nil,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

/// Opis sposobu przechwycenia zmiennej domknięcia (`upvalue`) z otaczającego zakresu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UpvalueDesc {
    /// `true` = lokalna zmienna bezpośrednio otaczającej ramki; `false` = upvalue otaczającej funkcji.
    pub is_local: bool,
    pub index: u16,
}

/// Skompilowany prototyp funkcji lub głównego skryptu Lua.
#[derive(Clone, Debug)]
pub struct Prototype {
    pub name: String,
    pub num_params: u8,
    pub is_vararg: bool,
    pub max_locals: u16,
    pub constants: Vec<ConstVal>,
    pub code: Vec<Op>,
    pub lines: Vec<u32>,
    pub upvalues: Vec<UpvalueDesc>,
    pub protos: Vec<Prototype>,
}

/// Zbiór instrukcji stosowego VM Lua 5.4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    LoadConst(u16),
    LoadNil,
    LoadBool(bool),
    Pop,
    Dup,

    GetLocal(u16),
    SetLocal(u16),
    GetUpvalue(u16),
    SetUpvalue(u16),
    GetGlobal(u16),
    SetGlobal(u16),
    CloseUpvalues(u16),

    NewTable,
    GetTable,
    SetTable,
    SetField(u16),
    GetField(u16),
    /// Dodaje `count` wartości ze stosu na kolejne indeksy tablicowe (1-based) tabeli pod spodem.
    TableAppend(u16),
    /// Dodaje wszystkie wartości z ostatniego wielowartościowego wywołania (`last_multi`) do tabeli.
    TableAppendMulti,

    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    Concat,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Lt,
    Le,
    Neg,
    Not,
    Len,
    BitNot,

    Jump(i32),
    JumpIfFalse(i32),
    JumpIfTrue(i32),
    /// Jeśli szczyt stosu jest fałszywy, skacze (zachowując wartość); w przeciwnym razie zdejmuje ze stosu.
    JumpIfFalseKeep(i32),
    /// Jeśli szczyt stosu jest prawdziwy, skacze (zachowując wartość); w przeciwnym razie zdejmuje ze stosu.
    JumpIfTrueKeep(i32),

    Closure(u16),
    /// Wywołanie funkcji: na stosie leży `[callee, arg1, ..., argN]`.
    /// `ret_count`: ile wartości pozostawić na stosie (`u8::MAX` = zachowaj wszystkie w `last_multi`).
    Call {
        arg_count: u8,
        ret_count: u8,
        /// Jeśli `true`, ostatni argument rozszerza się o `last_multi` (np. `f(a, g())` lub `f(...)`).
        expand_last: bool,
    },
    /// Wywołanie metody `obj:method(args...)` bez podwójnej ewaluacji `obj`.
    MethodCall {
        method_const: u16,
        arg_count: u8,
        ret_count: u8,
        expand_last: bool,
    },
    /// Zwraca `count` wartości ze stosu (lub rozszerza ostatnią o `last_multi`).
    Return {
        count: u8,
        expand_last: bool,
    },
    /// Wrzuca wszystkie argumenty `...` bieżącej ramki (pierwszy na stos, reszta do `last_multi`).
    VarArg {
        wanted: u8,
    },
    /// Pobiera `n`-tą wartość (`0`-based) z ostatniego wielowartościowego wyrażenia (albo `Nil`).
    PushMultiAt(u8),
}
