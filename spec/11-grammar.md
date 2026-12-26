# 11. Grammar

For whoever builds the compiler. The other pages explain the meaning.

`[ ]` is optional, `{ }` repeats, `|` is a choice. Words in quotes are written as they are.

## Pieces of text

```text
name        = letter or "_", then letters, digits or "_"
number      = digits with "_" between, "0x..", "0b..", with an optional ".5" and "e-3"
unit number = number directly followed by "s" or "deg"
text        = "..." | """..."""
filled text = $"...{ value [":" format] }..."      "{{" and "}}" are real braces
node path   = "$" [ "../" ... ] part { "/" part }  | $'...'   | "%" name   | "%" '...'
part        = name | ".."
```

- Text inside a `{value}` can have its own quotes: `$"{", ".join(names)}"`.
- `$"` starts filled text. `$'` starts a node path.
- `%` starts a unique node only where a value is expected. After a value it's the remainder.
- A node path ends at the first character that can't be part of it, so `$Door.opened` is the path `Door` and then `.opened`.
- Spaces and line ends don't matter, except for one rule: a body without braces starts on the same line as the `)` or `else` before it.

**Reserved words**, never usable as names: `abstract and as await base bool break case class const continue default do else enum false float for if in int interface is late namespace new not null or override private protected readonly return signal static string switch this true using var void while`.

After a `.` any word is allowed.

**Game words**, special only where the grammar below expects them: `after check cooldown enter every exit get go set stays state to tween when with`.

At the start of a statement, a game word is a name if the next piece is `=`, `.`, `[`, `++`, `--`, `?.` or a change operator like `+=`. Otherwise it is the game word.

## Files and classes

```text
file       = { using } [ "namespace" path ] { member type } 
           | { using } [ "namespace" path ] { tag } head { member } { small type }
using      = "using" path ";" | "using" name "=" text ";"
head       = [ "abstract" ] "class" name [ ":" type { "," type } ]
           | "interface" name
small type = { tag } [ "private" ] ( head "{" { member } "}" | enum )
enum       = "enum" name "{" name [ "=" value ] { "," name [ "=" value ] } [ "," ] "}"

member     = { tag } { modifier } ( field | function | constructor | signal | enum )
           | state | when | after | every
modifier   = "private" | "protected" | "static" | "const" | "readonly" | "late"
           | "override" | "abstract"
tag        = "[" name [ "(" arguments ")" ] "]"

field      = type name [ "=" value ] [ stays ] ( ";" | accessors )
stays      = "stays" value "to" value
accessors  = "{" [ "get" body ] [ "set" body ] "}"              in either order
function   = ( "void" | type ) name "(" parameters ")" ( body | ";" )
constructor= name "(" parameters ")" [ ":" "base" "(" arguments ")" ] body
signal     = "signal" name "(" parameters ")" ";"
parameters = [ parameter { "," parameter } ]
parameter  = type name [ "=" value ]
body       = "=>" one line | block

state      = [ "override" ] "state" name "{" { state member } "}"
state member = field | function | when | after | every
when       = "when" source [ "(" name { "," name } ")" ] body
source     = ( name | node path ) { ( "." | "?." ) name }
```

A `;` instead of a body is only for `abstract` functions and interfaces.

## Types

```text
path       = name { "." name }
type       = simple { "?" | "[]" }
simple     = path [ "<" type { "," type } ">" ] | "int" | "float" | "bool" | "string"
```

`Enemy?[]` is a list whose items can be null. `Enemy[]?` is a list that can itself be null.

## Statements

```text
statement  = block | variable | "if" ... | "while" ... | "for" ... | switch
           | "return" [ value ] ";" | "return" one line
           | "break" ";" | "continue" ";" | "go" name ";"
           | after | every | tween ";" | cooldown | check | change ";"

block      = "{" { statement } "}"
variable   = [ "const" ] ( type | "var" ) name [ "=" value ] [ stays ] [ "else" leave ] ";"
leave      = "return" [ value ] | "break" | "continue" | "go" name

if         = "if" "(" value ")" statement [ "else" statement ]
while      = "while" "(" value ")" statement
for        = "for" "(" type name [ "," type name ] "in" value ")" statement
switch     = "switch" "(" value ")" "{" { arm } "}"
arm        = ( bits { "," bits } | "default" ) "=>" ( block | one line )

after      = "after" time statement
every      = "every" time statement
time       = unit number | path | "(" value ")"
tween      = "tween" target "to" value "in" time [ "with" name ]
cooldown   = "cooldown" time [ "else" leave ] ";"
check      = "check" value ";"
change     = target ( "=" | "+=" | ... ) value | target ( "++" | "--" ) | call | "await" value
target     = postfix that can be changed, such as a.b.c or list[0]
call       = postfix that ends in "( )"
one line   = any of the statements above without a block, or a value, up to its ";"
```

- `variable` or `change`? It's a variable when a type is directly followed by a name.
- `return` followed by an action (`return burn();`) is only for `void` functions.
- In a `switch`, `Idle => run();` is always an arm, never a small function called `Idle`.
- In `tween` and `for`, the value before `in` can't itself use `in` unless it's in brackets.

## Values, weakest first

```text
value      = choice
choice     = fallback [ "?" value ":" value ]
fallback   = or { "??" or }
or         = and { ( "or" | "||" ) and }
and        = not { ( "and" | "&&" ) not }
not        = ( "not" | "!" ) not | compare
compare    = bits [ ( "==" | "!=" | "<" | "<=" | ">" | ">=" | [ "not" ] "in" ) bits ]
           | bits "is" [ "not" ] type | bits "as" type
bits       = "|", then "^", then "&", then "<<" ">>", then "+" "-", then "*" "/" "%"
prefix     = ( "-" | "~" ) prefix | "await" ( tween | prefix ) | postfix
postfix    = basic { "." name | "?." name | "(" arguments ")" | "[" value "]" }
arguments  = [ argument { "," argument } ]       argument = [ name ":" ] value
basic      = number | unit number | text | filled text | node path | name | "this" | "base"
           | "true" | "false" | "null" | "(" value ")" | list | dictionary | new
           | small function | switch value
list       = "[" [ value { "," value } [ "," ] ] "]"
dictionary = "{" [ value ":" value { "," value ":" value } [ "," ] ] "}"
new        = "new" type [ "(" arguments ")" ] [ "{" name "=" value { "," name "=" value } [ "," ] "}" ]
small function = ( name | "(" [ small parameter { "," small parameter } ] ")" ) "=>" ( block | one line )
small parameter = [ type ] name
switch value   = "switch" "(" value ")" "{" value arm { "," value arm } [ "," ] "}"
value arm      = ( bits { "," bits } | "default" ) "=>" value
```

- `as` can be followed by `??` or `else`: `data as int ?? 100`.
- After `is` and `as`, a `?` belongs to a choice: `body is Player ? 1 : 0`.
- The one line of a small function has no `;`. It ends at the `,` or `)` around it.
- A small function writes the type of a parameter only where Ember can't know it: `button.gui_input.connect((InputEvent event) => ...)` is an error, `Callable grow = (int n) => n + 1;` is fine.
- Comparisons can't be chained: `0 < x < 10` is an error.
