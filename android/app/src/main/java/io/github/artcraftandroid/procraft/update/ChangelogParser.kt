// i18n: literal file (pure release-note parser: headings, bullet markers and markdown syntax; no UI prose)
package io.github.artcraftandroid.procraft.update

import java.util.Locale

/**
 * Groups a GitHub release body into the update dialog's sections.
 *
 * Releases written for this app have `## New Features`, `## Fixes` and `## Improvements` headings
 * (or `###` / bold ones). GitHub's generated "What's Changed" lists are grouped by each bullet's
 * conventional-commit prefix or wording; anything that fits no section lands in [ReleaseNotes.other].
 * A body with no headings at all keeps its paragraphs or bullets as notes. "Contributors" and
 * "Full Changelog" sections are left out.
 */
object ChangelogParser {
    private enum class Section { FEATURES, FIXES, IMPROVEMENTS, OTHER, IGNORE, GENERIC }

    private val HEADING = Regex("""^\s{0,3}#{1,6}\s*(.+?)\s*#*\s*$""")
    private val BOLD_HEADING = Regex("""^\*\*([^*]+?)\*\*:?\s*$""")
    private val BULLET = Regex("""^\s*(?:[-*+•]|\d+[.)])(?:\s+(.*))?$""")
    private val HR = Regex("""^\s*(?:-{3,}|\*{3,}|_{3,})\s*$""")
    private val COMMENT = Regex("""<!--.*?-->""")
    private val LINK = Regex("""!?\[([^\]]*)]\(([^)]*)\)""")
    private val AUTOLINK = Regex("""<((?:https?|mailto):[^>]+)>""")
    private val CREATOR_SUFFIX = Regex("""\s+by\s+@[\w-]+(?:,\s*@[\w-]+)*\s+in\s+https?://\S+\s*$""", RegexOption.IGNORE_CASE)
    private val CHECKBOX = Regex("""^\[[ xX]]\s*""")
    private val CONVENTIONAL = Regex("""^([A-Za-z]+)(?:\([^)]*\))?!?:\s*(.*)$""")
    private val WHITESPACE = Regex("""\s+""")

    private val FEATURE_START = Regex("""^(?:add|adds|added|adding|new|introduc\w*|implement\w*|support(?:s|ed)?|allow(?:s|ed)?)\b""")
    private val FIX_START = Regex("""^(?:fix|fixes|fixed|fixing|resolve|resolves|resolved|correct|corrects|corrected|repair\w*)\b""")
    private val IMPROVEMENT_START = Regex(
        """^(?:improv\w*|enhanc\w*|update|updates|updated|optimiz\w*|optimis\w*|speed\w*|faster|perform\w*|polish\w*|tweak\w*|refactor\w*|clean\w*|reduce\w*|better)\b""",
    )
    private val FIX_WORDS = Regex("""\b(fix|fixes|fixed|bug|bugs|bugfix|hotfix|crash|regression|regressions)\b""")
    private val FEATURE_WORDS = Regex("""\b(feature|features|added|supports?|introduces?)\b""")
    private val IMPROVEMENT_WORDS = Regex("""\b(improv\w*|enhanc\w*|performance|faster|speed|optimiz\w*|optimis\w*)\b""")

    fun parse(body: String?): ReleaseNotes {
        if (body.isNullOrBlank()) return ReleaseNotes()
        val features = ArrayList<String>()
        val fixes = ArrayList<String>()
        val improvements = ArrayList<String>()
        val other = ArrayList<String>()
        var section = Section.GENERIC
        val paragraph = StringBuilder()
        // the list a bullet last went into, so an indented continuation line stays with its bullet
        var lastList: MutableList<String>? = null
        var lastIndex = -1

        fun addTo(target: Section, text: String, classifyBullet: Boolean) {
            val list: MutableList<String>? = when (target) {
                Section.FEATURES -> features
                Section.FIXES -> fixes
                Section.IMPROVEMENTS -> improvements
                Section.OTHER -> other
                Section.IGNORE -> null
                Section.GENERIC -> if (!classifyBullet) {
                    other
                } else {
                    when (classify(text)) {
                        Section.FEATURES -> features
                        Section.FIXES -> fixes
                        Section.IMPROVEMENTS -> improvements
                        else -> other
                    }
                }
            }
            if (list != null) {
                list += text
                lastList = list
                lastIndex = list.lastIndex
            }
        }

        fun flushParagraph() {
            if (paragraph.isEmpty()) return
            val text = clean(paragraph.toString())
            paragraph.clear()
            if (text.isNotEmpty()) addTo(section, text, classifyBullet = false)
        }

        val normalized = body.replace("\r\n", "\n").replace('\r', '\n')
        for (raw in normalized.lines()) {
            val line = raw.trim()
            val indented = raw.isNotEmpty() && (raw.first() == ' ' || raw.first() == '\t')
            if (line.isEmpty()) {
                flushParagraph()
                lastList = null
                continue
            }
            if (HR.matches(line)) {
                flushParagraph()
                lastList = null
                continue
            }
            val headingText = HEADING.matchEntire(line)?.groupValues?.get(1)
                ?: BOLD_HEADING.matchEntire(line)?.groupValues?.get(1)
                    ?.takeIf { classifyHeading(it) != Section.GENERIC }
            if (headingText != null) {
                flushParagraph()
                lastList = null
                section = classifyHeading(headingText)
                continue
            }
            val bullet = BULLET.matchEntire(line)
            if (bullet != null) {
                flushParagraph()
                val item = clean(CHECKBOX.replace(bullet.groupValues.getOrElse(1) { "" }.trim(), ""))
                if (item.isNotEmpty()) {
                    addTo(section, item, classifyBullet = true)
                } else {
                    lastList = null
                }
                continue
            }
            // a "Full Changelog" line GitHub appends without a heading
            if (cleanInline(line).lowercase(Locale.ROOT).let { it.startsWith("full changelog") || it.startsWith("new contributors") }) {
                flushParagraph()
                lastList = null
                continue
            }
            val continued = lastList
            if (indented && continued != null && lastIndex in continued.indices) {
                val more = clean(line)
                if (more.isNotEmpty()) continued[lastIndex] = continued[lastIndex] + " " + more
                continue
            }
            lastList = null
            if (paragraph.isNotEmpty()) paragraph.append(' ')
            paragraph.append(line)
        }
        flushParagraph()
        return ReleaseNotes(features, fixes, improvements, other)
    }

    private fun classifyHeading(raw: String): Section {
        val h = cleanInline(raw).lowercase(Locale.ROOT)
        if (h.isEmpty()) return Section.GENERIC
        if (h.contains("contributor") || h.contains("full changelog") || h.contains("thanks") || h.contains("authors")) {
            return Section.IGNORE
        }
        if (h.contains("what's changed") || h.contains("whats changed") || h == "changes" || h == "changed" || h == "changelog") {
            return Section.GENERIC
        }
        if (listOf("new feature", "feature", "what's new", "whats new", "highlight", "added", "addition").any { it in h }) {
            return Section.FEATURES
        }
        if (listOf("bug", "fix", "hotfix", "patch").any { it in h }) {
            return Section.FIXES
        }
        if (listOf("improvement", "improve", "enhancement", "enhance", "performance", "optimiz", "optimis", "polish", "tweak", "refactor").any { it in h }) {
            return Section.IMPROVEMENTS
        }
        if (listOf("other", "misc", "internals", "under the hood", "note").any { it in h }) {
            return Section.OTHER
        }
        return Section.GENERIC
    }

    private fun classify(text: String): Section {
        val trimmed = text.trim()
        val lower = trimmed.lowercase(Locale.ROOT)
        val conventional = CONVENTIONAL.matchEntire(trimmed)
        if (conventional != null) {
            when (conventional.groupValues[1].lowercase(Locale.ROOT)) {
                "feat", "feature" -> return Section.FEATURES
                "fix", "bugfix", "hotfix" -> return Section.FIXES
                "perf", "performance", "refactor", "style", "improve", "improvement", "update" -> return Section.IMPROVEMENTS
                "docs", "doc", "chore", "build", "ci", "test", "tests" -> return Section.OTHER
            }
        }
        return when {
            FIX_START.containsMatchIn(lower) -> Section.FIXES
            FEATURE_START.containsMatchIn(lower) -> Section.FEATURES
            IMPROVEMENT_START.containsMatchIn(lower) -> Section.IMPROVEMENTS
            FIX_WORDS.containsMatchIn(lower) -> Section.FIXES
            IMPROVEMENT_WORDS.containsMatchIn(lower) -> Section.IMPROVEMENTS
            FEATURE_WORDS.containsMatchIn(lower) -> Section.FEATURES
            else -> Section.OTHER
        }
    }

    private fun clean(text: String): String = cleanInline(text)

    private fun cleanInline(text: String): String {
        var s = COMMENT.replace(text, " ")
        s = LINK.replace(s) { m -> m.groupValues[1].ifBlank { m.groupValues[2] } }
        s = AUTOLINK.replace(s, "$1")
        s = s.replace("**", "").replace("__", "").replace("~~", "").replace("`", "")
        s = CREATOR_SUFFIX.replace(s, "")
        s = WHITESPACE.replace(s, " ").trim()
        // the markdown's own backslash escapes (e.g. 1\. )
        s = s.replace(Regex("""\\([\\`*_{}\[\]()#+\-.!])"""), "$1")
        return s
    }
}
