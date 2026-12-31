package io.github.artcraftandroid.procraft.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The release notes' grouping: named headings, GitHub's What's Changed bullets, and plain bodies. */
class ChangelogParserTest {
    @Test
    fun groupsBulletsUnderTheAppsThreeHeadings() {
        val body = """
            ## New Features
            - Brush search in the library
            - **New** layer [sharing](https://example.test/sharing) across artworks

            ## Fixes
            * Fixed a crash when exporting a PSD
            * `PSD` exports keep their groups

            ## Improvements
            - Faster startup on tablets
              continued on a second line
            - Better memory use
        """.trimIndent()
        val notes = ChangelogParser.parse(body)
        assertEquals(
            listOf(
                "Brush search in the library",
                "New layer sharing across artworks",
            ),
            notes.newFeatures,
        )
        assertEquals(
            listOf(
                "Fixed a crash when exporting a PSD",
                "PSD exports keep their groups",
            ),
            notes.fixes,
        )
        assertEquals(
            listOf(
                "Faster startup on tablets continued on a second line",
                "Better memory use",
            ),
            notes.improvements,
        )
        assertTrue(notes.other.isEmpty())
        assertTrue(notes.hasCategorized)
        assertFalse(notes.isEmpty)
    }

    @Test
    fun leavesOutContributorsAndFullChangelog() {
        val body = """
            ## Improvements
            - Faster brush engine

            ## New Contributors
            * @someone made their first contribution in https://example.test/pull/1

            **Full Changelog**: https://github.com/nuerem/ProCraft-Clone/compare/v0.1.0...v0.2.0
        """.trimIndent()
        val notes = ChangelogParser.parse(body)
        assertEquals(listOf("Faster brush engine"), notes.improvements)
        assertTrue(notes.newFeatures.isEmpty())
        assertTrue(notes.fixes.isEmpty())
        assertTrue(notes.other.isEmpty())
    }

    @Test
    fun sortsGitHubWhatsChangedBulletsByPrefixAndWording() {
        val body = """
            ## What's Changed
            * feat: add a symmetry ruler by @alice in https://github.com/nuerem/ProCraft-Clone/pull/1
            * fix: gallery thumbnail alignment by @bob in https://github.com/nuerem/ProCraft-Clone/pull/2
            * perf(canvas): speed up stroke replay by @carol in https://github.com/nuerem/ProCraft-Clone/pull/3
            * Added a keyboard shortcut for flipping by @dave in https://github.com/nuerem/ProCraft-Clone/pull/4
            * Resolved a crash on large canvases by @erin in https://github.com/nuerem/ProCraft-Clone/pull/5
            * Improved the brush list layout by @frank in https://github.com/nuerem/ProCraft-Clone/pull/6
            * Bump some dependency by @grace in https://github.com/nuerem/ProCraft-Clone/pull/7
        """.trimIndent()
        val notes = ChangelogParser.parse(body)
        assertEquals(
            listOf(
                "feat: add a symmetry ruler",
                "Added a keyboard shortcut for flipping",
            ),
            notes.newFeatures,
        )
        assertEquals(
            listOf(
                "fix: gallery thumbnail alignment",
                "Resolved a crash on large canvases",
            ),
            notes.fixes,
        )
        assertEquals(
            listOf(
                "perf(canvas): speed up stroke replay",
                "Improved the brush list layout",
            ),
            notes.improvements,
        )
        assertEquals(listOf("Bump some dependency"), notes.other)
    }

    @Test
    fun plainBodyBecomesOtherReleaseNotes() {
        val notes = ChangelogParser.parse("This release fixes export crashes.\n\nThanks for testing!")
        assertTrue(notes.newFeatures.isEmpty())
        assertTrue(notes.fixes.isEmpty())
        assertTrue(notes.improvements.isEmpty())
        assertEquals(listOf("This release fixes export crashes.", "Thanks for testing!"), notes.other)
        assertFalse(notes.hasCategorized)
    }

    @Test
    fun bulletsWithoutHeadingsAreSortedByTheirWording() {
        val notes = ChangelogParser.parse(
            """
            - Added a new eraser mode
            - Fixed pen pressure on ChromeOS
            - Improved pan and zoom
            - Updated translations
            """.trimIndent(),
        )
        assertEquals(listOf("Added a new eraser mode"), notes.newFeatures)
        assertEquals(listOf("Fixed pen pressure on ChromeOS"), notes.fixes)
        assertEquals(listOf("Improved pan and zoom", "Updated translations"), notes.improvements)
        assertTrue(notes.other.isEmpty())
    }

    @Test
    fun boldHeadingsWorkAsHeadings() {
        val notes = ChangelogParser.parse(
            """
            **New Features**
            - Layer folders

            **Fixes**
            - Importing a brush set
            """.trimIndent(),
        )
        assertEquals(listOf("Layer folders"), notes.newFeatures)
        assertEquals(listOf("Importing a brush set"), notes.fixes)
    }

    @Test
    fun numberedBulletsCheckboxesAndOtherHeadings() {
        val body = """
            ## Added
            1. Timeline scrubbing
            2. [x] Onion skin colours

            ## Other Changes
            - Bumped Gradle plugins
            - Docs cleanup
        """.trimIndent()
        val notes = ChangelogParser.parse(body)
        assertEquals(listOf("Timeline scrubbing", "Onion skin colours"), notes.newFeatures)
        assertEquals(listOf("Bumped Gradle plugins", "Docs cleanup"), notes.other)
    }

    @Test
    fun emptyBodiesAndEmptyItemsAreIgnored() {
        assertTrue(ChangelogParser.parse(null).isEmpty)
        assertTrue(ChangelogParser.parse("").isEmpty)
        assertTrue(ChangelogParser.parse("   \n\n  ").isEmpty)
        val notes = ChangelogParser.parse("## Fixes\n-\n- \n- Real fix\n---\n")
        assertEquals(listOf("Real fix"), notes.fixes)
    }

    @Test
    fun stripsLightMarkdownFromNotes() {
        val notes = ChangelogParser.parse(
            """
            ## Improvements
            - Tuned **bold**, `code`, ~~old~~ and <https://example.test/link> in notes
            - See [the handbook](https://example.test/handbook) for details
            """.trimIndent(),
        )
        assertEquals(
            listOf(
                "Tuned bold, code, old and https://example.test/link in notes",
                "See the handbook for details",
            ),
            notes.improvements,
        )
    }

    @Test
    fun htmlCommentsAreDropped() {
        val notes = ChangelogParser.parse("## Fixes\n- Fixed rotation <!-- internal note -->\n")
        assertEquals(listOf("Fixed rotation"), notes.fixes)
    }
}
