// keybr's C/C++ grammar (keybr-code/lib/syntax/lang_cpp.g and _ident.g), with only the keywords it uses.
start -> c_func ;

start_fproto -> c_func_proto ";" ;

start_stmt -> c_stmt ;

c_func -> c_func_proto _ c_func_body ;

c_func_proto -> c_type _ c_func_id "(" c_param_list ")" ;

c_type -> ( kw_char | kw_int | kw_long | kw_short | kw_void ) [ "*" [ "*" ] ] ;

c_param_list -> c_param [ "," _ c_param [ "," _ c_param ] ] ;

c_param -> c_type _ [ "&" ] c_var_id [ "[]" ] ;

c_arg_list -> c_arg [ "," _ c_arg [ "," _ c_arg ] ] ;

c_arg -> c_expr ;

c_func_body -> "{" _ c_stmt _ "}" ;

c_stmt -> ( c_var_stmt | c_call_stmt | c_if_stmt | c_return_stmt ) ;

c_var_stmt -> c_type _ c_var_id _ "=" _ c_expr ";" ;

c_call_stmt -> c_func_id "(" c_arg_list ")" ";" ;

c_if_stmt -> kw_if _ "(" c_expr ")" _ "{" _ c_call_stmt _ "}" ;

c_return_stmt -> kw_return _ c_expr ";" ;

c_expr -> c_unary_exp | c_binary_exp | c_ternary_exp ;

c_unary_exp -> ( "(*" c_var_id ")" | c_var_id ) ( "--" | "++" | "->" c_var_id ) ;

c_binary_exp -> "(" c_unary_exp ")"
  (
    _ "+" _ c_var_id
  | _ "-" _ c_var_id
  | _ "*" _ c_var_id
  | _ "/" _ c_var_id
  | _ "|" _ c_var_id
  | _ "&" _ c_var_id
  | _ "<<" _ c_var_id
  | _ ">>" _ c_var_id
  | _ "==" _ c_var_id
  | _ "!=" _ c_var_id
  | _ ">=" _ c_var_id
  | _ "<=" _ c_var_id
  )
  ;

c_ternary_exp -> c_unary_exp _ "?" _ c_unary_exp _ ":" _ c_unary_exp ;

c_func_id -> ( [ "std::" ] c_func_id_suffix ) | generic_function_name ;

c_func_id_suffix ->
    "abort"
  | "bsearch"
  | "calloc"
  | "exit"
  | "fclose"
  | "fflush"
  | "fopen"
  | "free"
  | "malloc"
  | "memcmp"
  | "memcpy"
  | "memmove"
  | "memset"
  | "printf"
  | "qsort"
  | "realloc"
  | "strcat"
  | "strcmp"
  | "strcmp"
  | "strcpy"
  | "strlen"
  | "strlen"
  ;

c_var_id -> [ [ ( "p" | "ptr" ) "_"  ] ] generic_variable_name ;

generic_variable_name ->
    "a"
  | "acc"
  | "actual"
  | "b"
  | "buffer"
  | "c"
  | [ ( "initial" | "new" | "bad" | "good" ) "_" ] "config"
  | "count"
  | "ctx"
  | "d"
  | [ ( "initial" | "new" | "bad" | "good"| "user" ) "_" ] "data"
  | "expected"
  | "f"
  | [ "my" "_" ] [ ( "data" | "config" | "image" ) "_" ] "file"
  | "h"
  | [ ( "min" | "max" ) "_" ] [ ( "inner" | "outer" ) "_" ] "height"
  | "i"
  | [ ( "first" | "last" | "prev" | "next" | "min" | "max" ) "_" ] "idx"
  | "image"
  | "img"
  | [ ( "first" | "last" | "prev" | "next" | "min" | "max" ) "_" ] "index"
  | "input"
  | ( "first" | "last" | "prev" | "next" ) "_" "item"
  | "iter"
  | ( "input" | "output" ) "_" "shape"
  | "j"
  | "k"
  | ( "first" | "last" | "prev" | "next" ) "_" "key"
  | ( "first" | "last" | "prev" | "next" | "min" | "max" ) "_" "layer"
  | [ ( "min" | "max" ) "_" ] "len"
  | "m"
  | "map"
  | "mask"
  | "n"
  | [ ( "file" | "dir" | "entry" ) "_" ] "name"
  | ( "first" | "last" | "prev" | "next" ) "_" "node"
  | "op"
  | [ ( "last" | "saved" ) "_" ] ( "out" | "output" )
  | "req"
  | "res"
  | [ ( "min" | "max" | "last" ) "_" ] "result"
  | "root"
  | "s"
  | [ ( "data" | "layer" | "image" ) "_" ] "shape"
  | [ ( "min" | "max" ) "_" ] [ ( "inner" | "outer" ) "_" ] "size"
  | "t"
  | "u"
  | "v"
  | ( "first" | "last" | "prev" | "next" | "min" | "max" ) "_" "value"
  | "w"
  | [ ( "min" | "max" ) "_" ] [ ( "inner" | "outer" ) "_" ] "width"
  | "x"
  | "y"
  | "z"
  ;

generic_function_name ->
    "add" [ "_" ( "item" | "node" | "entry" | "value" ) ]
  | "append"
  | "build"
  | "call"
  | "configure"
  | "copy" [ "_" ( "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | "create" [ "_" ( "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | "exec"
  | "find" [ "_" ( "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | "floor"
  | "get" [ "_" ( "state" | "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | "handle" [ "_" ( "req" | "request" | "res" | "response" ) ]
  | "init" [ "_" ( "state" | "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | [ [ "pre" ] "process" "_" ] [ "_" "user" ] "input"
  | "insert" [ "_" ( "item" | "node" | "entry" | "layer" ) ]
  | "len"
  | "load" [ "_" ( "state" | "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | "main"
  | "pop" [ "_" ( "item" | "node" | "entry" | "layer" ) ]
  | "process" [ "_" ( "item" | "file" | "config" ) ]
  | "push" [ "_" ( "item" | "node" | "entry" | "layer" ) ]
  | "read" [ "_" ( "state" | "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | "remove" [ "_" ( "state" | "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | "run" [ "_" ( "job" | "task" ) ]
  | "save" [ "_" ( "state" | "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | "search" [ "_" ( "item" | "value" | "entry" ) ]
  | "serialize" [ "_" ( "data" | "config" | "object" ) ]
  | ( "get" | "set" ) _ [ ( "file" | "data" | "image" | "layer" ) "_" ] [ "min" | "max" ] "size"
  | "store" [ "_" ( "state" | "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | "update" [ "_" ( "state" | "item" | "node" | "entry" | "layer" | "file" | "config" ) ]
  | [ ( "function" | "class" ) "_" ] "wrapper"
  ;

generic_class_name ->
    "Buffer"
  | "Builder"
  | "Cache"
  | "Channel"
  | "Client"
  | "Command"
  | "Component"
  | "Config"
  | "Connection"
  | "Context"
  | "Controller"
  | "Decoder"
  | "Descriptor"
  | "Dir"
  | "Dispatcher"
  | "Encoder"
  | "Entry"
  | "Error"
  | "Exception"
  | "Factory"
  | "File"
  | "Filter"
  | "Graph"
  | "Interval"
  | "Item"
  | "Job"
  | "Kernel"
  | "Layer"
  | "List"
  | "Loader"
  | "Matrix"
  | "Model"
  | "Module"
  | "Monitor"
  | "Mutex"
  | "Observer"
  | "Plugin"
  | "Point"
  | "Pool"
  | "Property"
  | "Provider"
  | "Range"
  | "Registry"
  | "Renderer"
  | "Resolver"
  | "Resource"
  | "Result"
  | "Scanner"
  | "Server"
  | "Service"
  | "Session"
  | "Size"
  | "State"
  | "Status"
  | "Store"
  | "Table"
  | "Task"
  | "Texture"
  | "Thread"
  | "Tracker"
  | "Transform"
  | "Tree"
  | "Vector"
  | "Watcher"
  | "Worker"
  | [ "Buffer" | "Connection" | "Error" | "File" | "Input" | "Plugin" | "Resource" | "State" | "Thread" ] "Manager"
  | [ "Change" | "Connection" | "Event" ] "Listener"
  | [ "Client" | "Server" ] ( "Request" | "Response" | "Router")
  | [ "Connection" | "Error" | "Event" | "Input" ] "Handler"
  | [ "Custom" | "Example" ] "Model"
  | [ "Data" | "Request" | "Response" | "Message" ] "Queue"
  | [ "File" | "Data" | "Input" | "Output" | "Memory" | "Message" | "Network" ] "Stream"
  | [ "File" | "Data" | "Stream" | "Log" | "Memory" | "Message" | "Network" ] ( "Reader" | "Writer" )
  | [ "File" | "State" | "Config" | "Default" ] "Adapter"
  | [ "Graph" | "List" | "Tree" ] "Node"
  | [ "Header" | "Body" | "Data" ] "Parser"
  | [ "Input" | "Data" | "User" ] "Validator"
  | [ "Request" | "Response" | "Document" ] ( "Body" | "Header" )
  ;

kw_char -> { :class(keyword) "char" };
kw_if -> { :class(keyword) "if" };
kw_int -> { :class(keyword) "int" };
kw_long -> { :class(keyword) "long" };
kw_return -> { :class(keyword) "return" };
kw_short -> { :class(keyword) "short" };
kw_void -> { :class(keyword) "void" };
