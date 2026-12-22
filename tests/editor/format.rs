use ember::editor::find::apply;
use ember::source::Span;

fn format(text: &str, part: Option<Span>) -> String {
    crate::ask(&[("a.ember", text)], |view, path, _| apply(view.text(path).unwrap(), &view.format(0, part)))
}

/// Tidies a file, and checks that doing it again changes nothing.
#[track_caller]
fn expect(before: &str, after: &str) {
    let once = format(before, None);
    assert_eq!(once, after);
    assert_eq!(format(&once, None), once, "the second time");
}

#[test]
fn spaces() {
    let code = |line: &str| format!("class A : Node\n\nvoid run() {{\n    {line}\n}}\n");
    for (before, after) in [
        ("int a=1+2*3;", "int a = 1 + 2 * 3;"),
        ("a+=-1 ;", "a += -1;"),
        ("print( a,b , - 1 );", "print(a, b, -1);"),
        ("if(a>-1&&!b)print(1);", "if (a > -1 && !b) print(1);"),
        ("if (a){go X;}else{b ++;}", "if (a) { go X; } else { b++; }"),
        ("Dictionary < string,int > d = {\"a\" :1};", "Dictionary<string, int> d = { \"a\": 1 };"),
        ("Player ? p=null;", "Player? p = null;"),
        ("int c=a?1:2;", "int c = a ? 1 : 2;"),
        ("p ?. hit( amount : 5 );", "p?.hit(amount: 5);"),
        ("int [] list = [ 1,2 ];", "int[] list = [1, 2];"),
        ("print(list [0]);", "print(list[0]);"),
        ("var f=(x,y)=>x+y;", "var f = (x, y) => x + y;"),
        ("tween $Door.position.y to 3.0 in 0.5s with bounce;", "tween $Door.position.y to 3.0 in 0.5s with bounce;"),
        ("every(a/2)print($\"{ a }  b\");", "every (a / 2) print($\"{ a }  b\");"),
        ("int d = a%b; %Start . show();", "int d = a % b; %Start.show();"),
        ("float x=- a;", "float x = -a;"),
        ("print(a);   // lined up", "print(a);   // lined up"),
        ("var i=new Item(\"a\"){price=2};", "var i = new Item(\"a\") { price = 2 };"),
        ("Func<int,Dictionary<string,int>> g = h;", "Func<int, Dictionary<string, int>> g = h;"),
        ("if (not(a in[1,2])) return - 1;", "if (not (a in [1, 2])) return -1;"),
        ("bool e = a>(b) ;", "bool e = a > (b);"),
    ] {
        expect(&code(before), &code(after));
    }
}

#[test]
fn indentation() {
    expect(
        "class A:Node,IUsable\n\n\n[Export]int a=1;\n  int b = 2 {\n set {\nb = value;\n}\n  }\n\nvoid run()\n{\n// first\nif (a) {\nprint(1);\n\n\nprint(2);   \n}\nelse {\nprint(\n1,\n2\n);\n// last\n}\nlist\n.where(e => {\nreturn true;\n})\n.select(e => e);\n\tint x = a\n+ b;\n}\nstate Idle {\n#region Hi\nvoid enter() => print(1);\n#endregion\n}\n",
        "class A : Node, IUsable\n\n\n[Export] int a = 1;\nint b = 2 {\n    set {\n        b = value;\n    }\n}\n\nvoid run()\n{\n    // first\n    if (a) {\n        print(1);\n\n\n        print(2);\n    } else {\n        print(\n            1,\n            2\n        );\n        // last\n    }\n    list\n        .where(e => {\n            return true;\n        })\n        .select(e => e);\n    int x = a\n        + b;\n}\nstate Idle {\n    #region Hi\n    void enter() => print(1);\n    #endregion\n}\n",
    );
    expect(
        "namespace X\n\nclass A : Node\n\nint kind() {\nreturn switch (a) {\nK.A => 1,\nK.B => 2,\ndefault => 3\n};\n}\n\nenum K {\nA,\nB\n}\n\nclass B : A {\nB() : base(1) {\n}\n}\n",
        "namespace X\n\nclass A : Node\n\nint kind() {\n    return switch (a) {\n        K.A => 1,\n        K.B => 2,\n        default => 3\n    };\n}\n\nenum K {\n    A,\n    B\n}\n\nclass B : A {\n    B() : base(1) {\n    }\n}\n",
    );
}

#[test]
fn only_the_selection() {
    let text = "class A : Node\n\nint a=1;\nint b=2;\nint c=3;\n";
    let at = text.find("int b").unwrap();
    assert_eq!(format(text, Some(Span::new(at, at + 3))), "class A : Node\n\nint a=1;\nint b = 2;\nint c=3;\n");
}

#[test]
fn texts_and_line_ends_stay() {
    let text = "class A : Node\r\n\r\nstring a = \"\"\"\r\n  two  =  lines\r\n\"\"\";\r\n/* as\r\n     it is */\r\nint b = 1;\r\n";
    expect(text, text);
}

/// Every script of the test games is tidy already, or tidying it changes only spaces.
#[test]
fn nothing_gets_lost_or_glued_together() {
    expect("int x = - -a;\n", "int x = - -a;\n");
    expect("int x = state - 5 + this.to -1;\n", "int x = state - 5 + this.to - 1;\n");
    expect("int x = -   a - -b;\n", "int x = -a - -b;\n");
    // What Ember can't read is an error, but it stays.
    for odd in ["int x = 1 @ 2;\n", "int   x = 5€;\n", "int x = 1; \\\nint y = 2;\n", "int x = 1; @\n", "/* a\n", "int x = 1;\n/*\n"] {
        let once = format(odd, None);
        let letters = |text: &str| text.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert_eq!(letters(&once), letters(odd));
        assert_eq!(format(&once, None), once, "{odd}");
    }
}

#[test]
fn whole_scripts() {
    let mut folders = vec![std::path::PathBuf::from("tests/games")];
    let mut count = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "ember") {
                let text = std::fs::read_to_string(&path).unwrap();
                let tidy = format(&text, None);
                let words = |t: &str| ember::lexer::lex(t).tokens.into_iter().map(|t| t.kind).collect::<Vec<_>>();
                assert_eq!(words(&text), words(&tidy), "{}", path.display());
                let changed: Vec<_> = text.lines().zip(tidy.lines()).filter(|(a, b)| a != b).collect();
                assert!(changed.is_empty(), "{}: {changed:#?}", path.display());
                count += 1;
            }
        }
    }
    assert!(count > 5);
}
