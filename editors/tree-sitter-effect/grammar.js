/**
 * @file Tree-sitter grammar for Effect Lang, a language that compiles to TypeScript with Effect.
 * It extends the TypeScript grammar with the constructs listed in docs/language.md.
 */

/// <reference types="tree-sitter-cli/dsl" />
// @ts-check

const defineGrammar = require('tree-sitter-typescript/common/define-grammar');

const TypeScript = defineGrammar('typescript');

const commaSep1 = (rule) => seq(rule, repeat(seq(',', rule)));

/** Names that the base grammars expose only as aliases of `identifier`. */
const typeName = ($) => alias($.identifier, $.type_identifier);
const propertyName = ($) => alias($.identifier, $.property_identifier);

module.exports = grammar(TypeScript, {
  name: 'effect',

  conflicts: ($, previous) => previous.concat([
    [$.try_statement, $.try_expression],
    [$.decorator, $.decorator_member_expression],
    [$.primary_expression, $.internal_module],
    [$.primary_expression, $.function_expression, $.generator_function],
    [$.expression, $.par_clause],
    [$.call_expression, $.par_clause],
    [$.primary_type, $.type_predicate],
    [$.asserts, $.type_predicate],
  ]),

  // `is` binds like a relational operator, more tightly than `===`, `|` and `&&`.
  precedences: ($, previous) => previous.concat([
    [
      'member',
      'template_call',
      'call',
      $.update_expression,
      'unary_void',
      'binary_exp',
      'binary_times',
      'binary_plus',
      'binary_shift',
      'binary_compare',
      'binary_relation',
      'is',
      'binary_equality',
      'bitwise_and',
      'bitwise_xor',
      'bitwise_or',
      'logical_and',
      'logical_or',
      'ternary',
      $.sequence_expression,
      $.arrow_function,
    ],
    ['unary', 'binary', $.await_expression, 'is'],
  ]),

  rules: {
    declaration: ($, previous) => choice(
      previous,
      $.fn_declaration,
      $.struct_declaration,
      $.error_declaration,
      $.service_declaration,
      $.layer_declaration,
    ),

    statement: ($, previous) => choice(
      previous,
      $.defer_statement,
    ),

    primary_expression: ($, previous) => choice(
      previous,
      $.fn_expression,
      $.match_expression,
      $.variant_expression,
      $.try_expression,
      $.scope_expression,
      $.each_expression,
      $.await_signal,
    ),

    expression: ($, previous) => choice(
      previous,
      $.is_expression,
      $.try_marker,
    ),

    // `fn name(params): A throws E uses R { … }.pipe(…)`
    fn_declaration: $ => prec.right('declaration', seq(
      'fn',
      field('name', $.identifier),
      field('type_parameters', optional($.type_parameters)),
      field('parameters', $.formal_parameters),
      optional($._signature),
      field('body', $.statement_block),
      optional($.pipe_clause),
    )),

    fn_expression: $ => prec.right(seq(
      'fn',
      field('type_parameters', optional($.type_parameters)),
      field('parameters', $.formal_parameters),
      optional($._signature),
      field('body', $.statement_block),
    )),

    _signature: $ => choice(
      seq(field('return_type', $.type_annotation), optional($.throws_clause), optional($.uses_clause)),
      seq($.throws_clause, optional($.uses_clause)),
      $.uses_clause,
    ),

    throws_clause: $ => seq('throws', $.type),

    uses_clause: $ => seq('uses', $.type),

    pipe_clause: $ => seq('.', 'pipe', $.arguments),

    // Data declarations

    struct_declaration: $ => seq('struct', field('name', typeName($)), field('body', $.field_block)),

    error_declaration: $ => seq('error', field('name', typeName($)), field('body', $.field_block)),

    field_block: $ => seq('{', repeat(seq(choice($.field_definition, $.getter_definition), optional(','))), '}'),

    getter_definition: $ => seq(
      'get',
      field('name', propertyName($)),
      '(',
      ')',
      optional(field('return_type', $.type_annotation)),
      field('body', $.statement_block),
    ),

    field_definition: $ => seq(
      field('name', propertyName($)),
      optional('?'),
      field('type', $.type_annotation),
      optional($.where_clause),
    ),

    where_clause: $ => prec.right(seq('where', commaSep1($.expression))),

    enum_declaration: $ => seq(
      'enum',
      field('name', $.identifier),
      field('body', $.enum_body),
    ),

    enum_body: $ => seq('{', repeat(seq($.variant_definition, optional(','))), '}'),

    variant_definition: $ => seq(field('name', propertyName($)), optional(field('fields', $.field_block))),

    service_declaration: $ => seq(
      'service',
      field('name', typeName($)),
      '{',
      repeat($.service_method),
      '}',
    ),

    service_method: $ => seq(
      'fn',
      field('name', propertyName($)),
      field('parameters', $.formal_parameters),
      optional($._signature),
    ),

    layer_declaration: $ => seq(
      'layer',
      field('name', $.identifier),
      optional(field('parameters', $.formal_parameters)),
      ':',
      field('service', choice($.identifier, $.nested_identifier)),
      field('body', $.statement_block),
    ),

    // Expressions

    match_expression: $ => seq(
      'match',
      field('value', $.parenthesized_expression),
      '{',
      optional(seq(commaSep1($.match_arm), optional(','))),
      '}',
    ),

    match_arm: $ => seq(
      field('pattern', $.match_patterns),
      '=>',
      field('body', choice($.statement_block, $.expression, $._arm_jump)),
    ),

    // `throw`, `return`, `break` and `continue` as a whole arm, without a semicolon.
    _arm_jump: $ => choice(
      alias($.arm_throw, $.throw_statement),
      alias($.arm_return, $.return_statement),
      alias('break', $.break_statement),
      alias('continue', $.continue_statement),
    ),

    arm_throw: $ => seq('throw', $.expression),

    arm_return: $ => prec.right(seq('return', optional($.expression))),

    match_patterns: $ => seq($._match_pattern, repeat(seq('|', $._match_pattern))),

    _match_pattern: $ => choice(
      $.variant_pattern,
      $.number,
      $.string,
      $.true,
      $.false,
      $.null,
      $.undefined,
      alias('_', $.wildcard_pattern),
      seq('-', $.number),
    ),

    variant_pattern: $ => prec.right(seq(
      '.',
      field('name', alias($.identifier, $.variant_name)),
      optional(seq('(', field('binding', choice($.identifier, $._destructuring_pattern)), ')')),
    )),

    variant_expression: $ => seq(
      '.',
      field('name', alias($.identifier, $.variant_name)),
      field('arguments', $.arguments),
    ),

    // Right-associative, so that `|` after a variant continues the list of variants.
    is_expression: $ => prec.right('is', seq(
      field('left', $.expression),
      'is',
      optional('not'),
      '.',
      field('variant', alias($.identifier, $.variant_name)),
      repeat(seq('|', '.', field('variant', alias($.identifier, $.variant_name)))),
    )),

    try_expression: $ => prec.right(seq(
      'try',
      field('body', $.statement_block),
      repeat1(field('handler', $.catch_clause)),
    )),

    // The `try` marker before a call: `try JSON.parse(text)`.
    try_marker: $ => prec.right('unary_void', seq('try', field('argument', $.primary_expression))),

    scope_expression: $ => seq('scope', field('body', $.statement_block)),

    // `each (const x of xs) [par N] { … }`: a list with one element per iteration.
    each_expression: $ => seq(
      'each',
      $._for_header,
      optional($.par_clause),
      field('body', $.statement_block),
    ),

    await_signal: _ => seq('await', '.', 'signal'),

    // Statements

    catch_clause: $ => seq(
      'catch',
      optional(choice(
        seq(
          '(',
          field('parameter', choice($.identifier, $._destructuring_pattern)),
          optional(seq(':', field('tags', seq($.variant_pattern, repeat(seq('|', $.variant_pattern)))))),
          ')',
        ),
        field('tags', seq($.variant_pattern, repeat(seq('|', $.variant_pattern)))),
      )),
      field('body', $.statement_block),
    ),

    for_in_statement: $ => seq(
      'for',
      optional('await'),
      $._for_header,
      optional($.par_clause),
      field('body', $.statement),
    ),

    par_clause: $ => seq('par', field('limit', $.primary_expression)),

    defer_statement: $ => seq('defer', $.statement),

    lexical_declaration: $ => seq(
      field('kind', choice('let', 'const')),
      commaSep1($.variable_declarator),
      choice($.release_clause, $._semicolon),
    ),

    release_clause: $ => seq('release', choice($.statement_block, $.expression_statement)),

    // Several catch arms, each for a tag or for everything.
    try_statement: $ => prec.right(seq(
      'try',
      field('body', $.statement_block),
      repeat(field('handler', $.catch_clause)),
      optional(field('finalizer', $.finally_clause)),
    )),

    type_alias_declaration: $ => seq(
      'type',
      field('name', $._type_identifier),
      field('type_parameters', optional($.type_parameters)),
      '=',
      field('value', $.type),
      optional($.where_clause),
      $._semicolon,
    ),
  },
});
