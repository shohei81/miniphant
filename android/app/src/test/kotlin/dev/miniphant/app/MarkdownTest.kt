package dev.miniphant.app

import dev.miniphant.app.Markdown.Block
import dev.miniphant.app.Markdown.Inline
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.mphant_ffi.MarkdownPiece

class MarkdownTest {
    private fun text(text: String) = Inline.Text(text)

    private fun paragraph(vararg inline: Inline) = Block.Paragraph(inline.toList())

    @Test
    fun emphasis_code_and_links_inside_a_paragraph() {
        assertEquals(
            listOf(
                paragraph(
                    text("Run "),
                    Inline.Code("cargo test"),
                    text(" and "),
                    Inline.Strong(listOf(text("do not "), Inline.Emphasis(listOf(text("push"))))),
                    text(", see "),
                    Inline.Link(listOf(text("the docs")), "https://example.com/a_(b)"),
                    text("."),
                ),
            ),
            Markdown.parse("Run `cargo test` and **do not *push***, see [the docs](https://example.com/a_(b))."),
        )
    }

    @Test
    fun an_address_of_the_machine_ends_where_japanese_goes_on() {
        val address = "http://localhost:5173/a"
        assertEquals(
            listOf(paragraph(Inline.Link(listOf(text(address)), address), text("を開いてください。"))),
            Markdown.parse("${address}を開いてください。"),
        )
    }

    @Test
    fun an_html_file_is_a_link_and_other_files_are_named() {
        assertEquals(
            listOf(paragraph(Inline.Link(listOf(text("the slides")), "out/slides.html#3"), text(" from "), text("the notes"))),
            Markdown.parse("[the slides](out/slides.html#3) from [the notes](notes.md)"),
        )
    }

    @Test
    fun an_unfinished_reply_shows_as_far_as_it_goes() {
        // What a streaming agent has sent so far: the fence and the emphasis are still open.
        assertEquals(
            listOf(paragraph(text("Here **it")), Block.Code("fn main() {", "rust")),
            Markdown.parse("Here **it\n```rust\nfn main() {"),
        )
    }

    @Test
    fun pipe_tables_parse_headers_and_rows() {
        assertEquals(
            listOf(
                Block.Table(
                    listOf(listOf(text("Name")), listOf(text("Value"))),
                    listOf(
                        listOf(listOf(text("a")), listOf(text("1"))),
                        listOf(listOf(text("b")), listOf(Inline.Code("x"))),
                    ),
                ),
            ),
            Markdown.parse("| Name | Value |\n| --- | :---: |\n| a | 1 |\n| b | `x` |"),
        )
    }

    @Test
    fun svg_fences_and_raw_svg_become_svg_blocks() {
        assertEquals(
            listOf(Block.Svg("<svg><circle r=\"1\"/></svg>")),
            Markdown.parse("```svg\n<svg><circle r=\"1\"/></svg>\n```"),
        )
        assertEquals(
            listOf(Block.Svg("<svg width=\"10\">\n<rect/>\n</svg>")),
            Markdown.parse("<svg width=\"10\">\n<rect/>\n</svg>"),
        )
        assertEquals(
            listOf(Block.Code("<svg/>", "xml")),
            Markdown.parse("```xml\n<svg/>\n```"),
        )
    }

    @Test
    fun markdown_and_html_images_become_image_blocks() {
        assertEquals(
            listOf(Block.Image("A cat", "https://example.com/cat.png")),
            Markdown.parse("![A cat](https://example.com/cat.png)"),
        )
        assertEquals(
            listOf(Block.Image("A dog", "data:image/png;base64,AAAA")),
            Markdown.parse("<img src=\"data:image/png;base64,AAAA\" alt=\"A dog\">"),
        )
    }

    @Test
    fun identifiers_keep_their_underscores_and_stars() {
        assertEquals(
            listOf(paragraph(text("set MPHANT_HOME to a_b_c and compute 2 * 3 * 4"))),
            Markdown.parse("set MPHANT_HOME to a_b_c and compute 2 * 3 * 4"),
        )
    }

    @Test
    fun lists_nest_and_keep_their_numbers() {
        assertEquals(
            listOf(
                Block.Items(
                    3,
                    listOf(
                        listOf(paragraph(text("first")), Block.Items(null, listOf(listOf(paragraph(text("inner")))))),
                        listOf(paragraph(text("second goes on"))),
                    ),
                ),
                paragraph(text("after")),
            ),
            Markdown.parse("3. first\n   - inner\n4. second\ngoes on\n\nafter"),
        )
    }

    @Test
    fun items_with_a_box_are_ticked_or_not() {
        assertEquals(
            listOf(
                Block.Items(
                    null,
                    listOf(listOf(paragraph(text("clean"))), listOf(paragraph(text("test"))), listOf(paragraph(text("[x]y")))),
                    mapOf(0 to true, 1 to false),
                ),
            ),
            Markdown.parse("- [x] clean\n- [ ] test\n- [x]y"),
        )
    }

    @Test
    fun only_web_and_mail_addresses_become_links() {
        assertEquals(
            listOf(
                paragraph(
                    text("[tap](javascript:alert(1)) or "),
                    Inline.Link(listOf(text("https://a.b/c")), "https://a.b/c"),
                    text("."),
                ),
            ),
            Markdown.parse("[tap](javascript:alert(1)) or https://a.b/c."),
        )
    }

    @Test
    fun a_link_to_a_file_is_only_its_text() {
        assertEquals(
            listOf(paragraph(text("See "), text("relay.rs"), text(" there."))),
            Markdown.parse("See [relay.rs](src/relay.rs:12) there."),
        )
        assertEquals(listOf(paragraph(text("relay"))), Markdown.parse("[relay](relay.rs:12)"))
    }

    @Test
    fun quotes_headings_rules_and_breaks() {
        assertEquals(
            listOf(
                Block.Heading(2, listOf(text("Plan"))),
                Block.Quote(listOf(paragraph(text("one"), Inline.Break, text("two")))),
                Block.Rule,
            ),
            Markdown.parse("## Plan\n> one  \n> two\n\n---"),
        )
    }

    @Test
    fun pictures_among_words_stand_on_their_own() {
        assertEquals(
            listOf(
                paragraph(text("Before")),
                Block.Image("the page", "out/page 1.png"),
                paragraph(text("and after.")),
            ),
            Markdown.parse("Before ![the page](<out/page 1.png>) and after."),
        )
    }

    @Test
    fun formulas_stay_in_their_words_and_displayed_ones_stand_alone() {
        val pieces = listOf(
            MarkdownPiece.Text("- So **"),
            MarkdownPiece.Math("a_1 * b", false),
            MarkdownPiece.Text("** holds:\n  "),
            MarkdownPiece.Math("\\sum_i | x |", true),
            MarkdownPiece.Text("\n- `x`"),
        )
        assertEquals(
            listOf(
                Block.Items(
                    null,
                    listOf(
                        listOf(
                            paragraph(
                                text("So "),
                                Inline.Strong(listOf(Inline.Formula("a_1 * b", false))),
                                text(" holds:"),
                            ),
                            Block.Formula("\\sum_i | x |"),
                        ),
                        listOf(paragraph(Inline.Code("x"))),
                    ),
                ),
            ),
            Markdown.parse(pieces),
        )
    }
}
