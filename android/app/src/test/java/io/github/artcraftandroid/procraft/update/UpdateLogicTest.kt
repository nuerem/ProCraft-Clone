package io.github.artcraftandroid.procraft.update

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The updater's pure logic: semver, asset matching, checksums, release decisions and formatting. */
class UpdateLogicTest {
    private val hexA = "a".repeat(64)
    private val hexB = "b".repeat(64)
    private val hexC = "c".repeat(64)

    @Test
    fun semverOrdersFieldsAndPreReleasesAsSemverDoes() {
        val ordered = listOf(
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.1.0",
            "2.0.0",
        ).map { requireNotNull(parseVersion(it)) { "could not parse $it" } }
        for (i in 0 until ordered.size - 1) {
            assertTrue("${ordered[i]} < ${ordered[i + 1]}", ordered[i] < ordered[i + 1])
            assertTrue("${ordered[i + 1]} > ${ordered[i]}", ordered[i + 1] > ordered[i])
        }
        assertEquals(0, ordered[7].compareTo(parseVersion("1.0.0+build.5")))
    }

    @Test
    fun parsesVersionsWithVPrefixTwoPartAndNightlySuffix() {
        assertEquals(parseVersion("1.2.3"), parseVersion("v1.2.3"))
        assertEquals(parseVersion("1.2.3"), parseVersion("V1.2.3"))
        assertEquals(parseVersion("1.2.3"), parseVersion("  v1.2.3+build.9  "))
        assertEquals(parseVersion("1.2.0"), parseVersion("1.2"))
        assertEquals(parseVersion("0.1.0-beta"), parseVersion("0.1.0-beta-nightly.20261230.1"))
        assertEquals(parseVersion("0.1.0"), parseVersion("0.1.0-nightly.20261230.12"))
        // a nightly compares as the release it was built from, not as something newer
        assertFalse(isNewerVersion("0.1.0-beta-nightly.20261230.1", "0.1.0-beta"))
        assertTrue(isNewerVersion("0.1.0", "0.1.0-beta-nightly.20261230.1"))
    }

    @Test
    fun rejectsUnreadableVersions() {
        for (bad in listOf(null, "", "   ", "nightly", "latest", "1.2.3.4", "1.x.3", "v", "1.2.3-")) {
            assertNull("expected null for $bad", parseVersion(bad))
        }
        assertNull(compareVersions("1.0.0", "bogus"))
        assertNull(compareVersions("bogus", "1.0.0"))
    }

    @Test
    fun newerVersionComparisonTreatsAnUnreadableCurrentAsOlder() {
        assertTrue(isNewerVersion("0.2.0", "0.1.0"))
        assertTrue(isNewerVersion("v0.2.0", "0.1.0-beta"))
        assertTrue(isNewerVersion("0.1.0", "0.1.0-beta"))
        assertTrue(isNewerVersion("0.1.0-beta.2", "0.1.0-beta"))
        assertFalse(isNewerVersion("0.1.0", "0.1.0"))
        assertFalse(isNewerVersion("0.0.9", "0.1.0"))
        assertTrue(isNewerVersion("0.1.0", "not-a-version"))
        assertFalse(isNewerVersion("not-a-version", "0.1.0"))
    }

    @Test
    fun tagAndVersionHelpers() {
        assertEquals("1.2.3", stripTagPrefix("v1.2.3"))
        assertEquals("1.2.3-beta", stripTagPrefix("V1.2.3-beta"))
        assertEquals("1.2.3", stripTagPrefix("1.2.3"))
        assertEquals("", stripTagPrefix(null))
        assertEquals("1.2.3-beta", versionKey("v1.2.3-beta-nightly.20261230.2"))
        assertEquals("v1.2.3-beta", versionBadge("1.2.3-beta"))
        assertEquals("v1.2.3", versionBadge("v1.2.3"))
    }

    @Test
    fun selectsTheArm64ApkOfEachFlavorFromReleaseWorkflowNames() {
        val assets = listOf(
            ReleaseAsset("procraft-0.2.0-android-arm64.apk", 10_000_000, "https://example.test/full-arm64.apk"),
            ReleaseAsset("procraft-0.2.0-android-legacy-armeabi-v7a.apk", 9_000_000, "https://example.test/full-legacy.apk"),
            ReleaseAsset("procraft-0.2.0-android-x86_64.apk", 10_100_000, "https://example.test/full-x86.apk"),
            ReleaseAsset("procraft-pocket-0.1.0-alpha-android-arm64.apk", 8_000_000, "https://example.test/pocket-arm64.apk"),
            ReleaseAsset("procraft-pocket-0.1.0-alpha-android-legacy-armeabi-v7a.apk", 7_000_000, "https://example.test/pocket-legacy.apk"),
            ReleaseAsset("procraft-pocket-0.1.0-alpha-android-x86_64.apk", 8_100_000, "https://example.test/pocket-x86.apk"),
            ReleaseAsset("SHA256SUMS.txt", 512, "https://example.test/SHA256SUMS.txt"),
        )
        assertEquals("procraft-0.2.0-android-arm64.apk", selectApkAsset(assets, UpdateFlavor.FULL)?.name)
        assertEquals("procraft-pocket-0.1.0-alpha-android-arm64.apk", selectApkAsset(assets, UpdateFlavor.POCKET)?.name)
    }

    @Test
    fun assetMatchingKnowsArm64V8aFullAndExcludesOtherAbis() {
        val assets = listOf(
            ReleaseAsset("procraft-0.2.0-android-legacy-armeabi-v7a.apk", 1, "https://example.test/legacy.apk"),
            ReleaseAsset("procraft-0.2.0-android-x86_64.apk", 1, "https://example.test/x86.apk"),
            ReleaseAsset("ProCraft-0.2.0-android-arm64-v8a.apk", 2, "https://example.test/arm64v8a.apk"),
            ReleaseAsset("procraft-pocket-0.1.0-alpha-android-arm64-v8a.apk", 2, "https://example.test/pocket.apk"),
        )
        assertEquals("ProCraft-0.2.0-android-arm64-v8a.apk", selectApkAsset(assets, UpdateFlavor.FULL)?.name)
        assertEquals("procraft-pocket-0.1.0-alpha-android-arm64-v8a.apk", selectApkAsset(assets, UpdateFlavor.POCKET)?.name)
        // full builds are preferred by name when both are offered, and pocket is never picked for full
        val both = listOf(
            ReleaseAsset("procraft-0.2.0-android-arm64.apk", 1, "https://example.test/a.apk"),
            ReleaseAsset("procraft-full-0.2.0-android-arm64.apk", 1, "https://example.test/b.apk"),
            ReleaseAsset("procraft-pocket-0.2.0-android-arm64.apk", 1, "https://example.test/c.apk"),
        )
        assertEquals("procraft-full-0.2.0-android-arm64.apk", selectApkAsset(both, UpdateFlavor.FULL)?.name)
        assertEquals("procraft-pocket-0.2.0-android-arm64.apk", selectApkAsset(both, UpdateFlavor.POCKET)?.name)
        assertNull(selectApkAsset(both.filter { it.name.contains("pocket") }, UpdateFlavor.FULL))
        assertNull(selectApkAsset(both.filter { !it.name.contains("pocket") }, UpdateFlavor.POCKET))
        assertNull(selectApkAsset(emptyList(), UpdateFlavor.FULL))
        assertNull(selectApkAsset(listOf(ReleaseAsset("notes.txt", 1, "https://example.test/n.txt")), UpdateFlavor.FULL))
        assertTrue(matchesAbi("procraft-1.0-android-arm64.apk", "arm64-v8a"))
        assertTrue(matchesAbi("procraft-1.0-android-arm64-v8a.apk", "arm64-v8a"))
        assertFalse(matchesAbi("procraft-1.0-android-legacy-armeabi-v7a.apk", "arm64-v8a"))
        assertFalse(matchesAbi("procraft-1.0-android-x86_64.apk", "arm64-v8a"))
        assertTrue(matchesAbi("procraft-1.0-android-legacy-armeabi-v7a.apk", "armeabi-v7a"))
        assertTrue(matchesAbi("procraft-1.0-android-x86_64.apk", "x86_64"))
    }

    @Test
    fun pocketTakesItsVersionFromItsOwnApkWhileFullTakesTheTag() {
        assertEquals("0.1.0-alpha", versionFromAssetName("procraft-pocket-0.1.0-alpha-android-arm64.apk", UpdateFlavor.POCKET))
        assertEquals("0.2.0", versionFromAssetName("procraft-0.2.0-android-arm64.apk", UpdateFlavor.FULL))
        assertNull(versionFromAssetName("procraft-pocket-android-arm64.apk", UpdateFlavor.POCKET))
        assertNull(versionFromAssetName("SHA256SUMS.txt", UpdateFlavor.POCKET))

        // the release tag is the full app's version; Pocket's own version lives in its asset name
        assertEquals("0.1.0-alpha", candidateVersion("v0.0.9-beta", UpdateFlavor.POCKET, "procraft-pocket-0.1.0-alpha-android-arm64.apk"))
        assertEquals("0.0.9-beta", candidateVersion("v0.0.9-beta", UpdateFlavor.POCKET, "procraft-pocket-bogus-android-arm64.apk"))
        assertEquals("0.0.9-beta", candidateVersion("v0.0.9-beta", UpdateFlavor.POCKET, null))
        assertEquals("0.2.0-beta", candidateVersion("v0.2.0-beta", UpdateFlavor.FULL, "procraft-0.2.0-beta-android-arm64.apk"))
    }

    @Test
    fun checksumsNormalizeAndParseSumFiles() {
        assertEquals(hexA, normalizeSha256("sha256:$hexA"))
        assertEquals(hexB, normalizeSha256("SHA256:" + hexB.uppercase()))
        assertEquals(hexC, normalizeSha256("  $hexC  "))
        assertNull(normalizeSha256(null))
        assertNull(normalizeSha256(""))
        assertNull(normalizeSha256("sha256:1234"))
        assertNull(normalizeSha256("md5:" + hexA))

        val sums = """
            $hexA  procraft-0.2.0-android-legacy-armeabi-v7a.apk
            $hexB *procraft-0.2.0-android-arm64.apk
            $hexC  dist/procraft-pocket-0.1.0-alpha-android-arm64.apk
        """.trimIndent()
        assertEquals(hexB, checksumFor(sums, "procraft-0.2.0-android-arm64.apk"))
        assertEquals(hexC, checksumFor(sums, "procraft-pocket-0.1.0-alpha-android-arm64.apk"))
        assertNull(checksumFor(sums, "procraft-0.2.0-android-x86_64.apk"))
        assertEquals(hexA, checksumFor("$hexA\n", "anything.apk"))
        assertEquals(hexC, checksumFor("  $hexC  ", "anything.apk"))
        assertNull(checksumFor(null, "anything.apk"))
        assertNull(checksumFor("", "anything.apk"))
        assertNull(checksumFor("not a checksum", "anything.apk"))
    }

    @Test
    fun findsTheReleasesChecksumAsset() {
        val assets = listOf(
            ReleaseAsset("procraft-0.2.0-android-arm64.apk", 1, "https://example.test/a.apk"),
            ReleaseAsset("procraft-0.2.0-android-arm64.apk.sha256", 70, "https://example.test/a.sha256"),
            ReleaseAsset("SHA256SUMS.txt", 300, "https://example.test/SHA256SUMS.txt"),
        )
        assertEquals("SHA256SUMS.txt", findChecksumAsset(assets, "procraft-0.2.0-android-arm64.apk")?.name)
        val noSums = assets.filter { it.name != "SHA256SUMS.txt" }
        assertEquals("procraft-0.2.0-android-arm64.apk.sha256", findChecksumAsset(noSums, "procraft-0.2.0-android-arm64.apk")?.name)
        val onlyApks = assets.filter { it.name.endsWith(".apk") }
        assertNull(findChecksumAsset(onlyApks, "procraft-0.2.0-android-arm64.apk"))
    }

    private fun release(
        tag: String = "v0.2.0",
        body: String = "## New Features\n- Faster brush search\n## Fixes\n- Fixed export crash",
        assets: List<ReleaseAsset> = listOf(
            ReleaseAsset(
                "procraft-0.2.0-android-arm64.apk",
                12_345_678L,
                "https://example.test/download/full.apk",
                digest = "sha256:$hexA",
            ),
            ReleaseAsset("procraft-pocket-0.1.0-alpha-android-arm64.apk", 9_876_543L, "https://example.test/download/pocket.apk"),
            ReleaseAsset("SHA256SUMS.txt", 250L, "https://example.test/download/SHA256SUMS.txt"),
        ),
        prerelease: Boolean = false,
        draft: Boolean = false,
    ) = ReleaseInfo(
        tagName = tag,
        name = "ProCraft $tag",
        body = body,
        publishedAt = "2026-12-30T10:15:30Z",
        htmlUrl = "https://github.com/nuerem/ProCraft-Clone/releases/tag/$tag",
        assets = assets,
        prerelease = prerelease,
        draft = draft,
    )

    @Test
    fun decidesAnAvailableFullUpdateFromTheRelease() {
        val check = decideUpdate(release(), currentVersion = "0.1.0-beta", flavor = UpdateFlavor.FULL)
        assertTrue(check is UpdateCheck.Available)
        val available = check as UpdateCheck.Available
        assertEquals("0.2.0", available.update.version)
        assertEquals("procraft-0.2.0-android-arm64.apk", available.update.assetName)
        assertEquals(12_345_678L, available.update.assetSize)
        assertEquals("https://example.test/download/full.apk", available.update.downloadUrl)
        assertEquals(hexA, available.update.sha256)
        assertNull(available.checksumAsset)
        assertEquals(parsePublishedAt("2026-12-30T10:15:30Z"), available.update.publishedAtMs)
        assertEquals(listOf("Faster brush search"), available.update.notes.newFeatures)
        assertEquals(listOf("Fixed export crash"), available.update.notes.fixes)
        assertEquals("https://github.com/nuerem/ProCraft-Clone/releases/tag/v0.2.0", available.update.releaseUrl)
    }

    @Test
    fun decidesUpToDateForEqualOrOlderReleases() {
        val same = decideUpdate(release(), "0.2.0", UpdateFlavor.FULL)
        assertTrue(same is UpdateCheck.UpToDate)
        assertEquals("0.2.0", (same as UpdateCheck.UpToDate).latestVersion)
        val older = decideUpdate(release(tag = "v0.1.0"), "0.2.0", UpdateFlavor.FULL)
        assertTrue(older is UpdateCheck.UpToDate)
        val nightlies = decideUpdate(release(), "0.2.0-nightly.20261230.1", UpdateFlavor.FULL)
        assertTrue(nightlies is UpdateCheck.UpToDate)
    }

    @Test
    fun pocketComparesItsOwnVersionNotTheFullAppsTag() {
        // the tag is the full app's 0.2.0, while Pocket's APK is still 0.1.0-alpha
        val available = decideUpdate(release(), "0.0.9-beta", UpdateFlavor.POCKET)
        assertTrue(available is UpdateCheck.Available)
        val update = (available as UpdateCheck.Available).update
        assertEquals("0.1.0-alpha", update.version)
        assertEquals("procraft-pocket-0.1.0-alpha-android-arm64.apk", update.assetName)
        assertEquals(9_876_543L, update.assetSize)
        // no digest on the pocket asset: the release's checksum file is named to read
        assertNull(update.sha256)
        assertEquals("SHA256SUMS.txt", available.checksumAsset?.name)

        // Pocket already at 0.1.0-alpha is not offered its own build again, whatever the full tag says
        val same = decideUpdate(release(), "0.1.0-alpha", UpdateFlavor.POCKET)
        assertTrue(same is UpdateCheck.UpToDate)
        assertEquals("0.1.0-alpha", (same as UpdateCheck.UpToDate).latestVersion)

        // once the checksum file has been read, the pocket update carries the hash
        val withSums = decideUpdate(release(), "0.0.9-beta", UpdateFlavor.POCKET, checksumText = "$hexB  procraft-pocket-0.1.0-alpha-android-arm64.apk\n")
        val filled = (withSums as UpdateCheck.Available).update
        assertEquals(hexB, filled.sha256)
        assertNull(withSums.checksumAsset)
    }

    @Test
    fun reportsMissingAssetsOnlyWhenTheReleaseIsActuallyNewer() {
        val onlyPocket = release(assets = listOf(ReleaseAsset("procraft-pocket-0.1.0-alpha-android-arm64.apk", 1, "https://example.test/p.apk")))
        val noFull = decideUpdate(onlyPocket, "0.1.0-beta", UpdateFlavor.FULL)
        assertTrue(noFull is UpdateCheck.NoAsset)
        assertEquals("0.2.0", (noFull as UpdateCheck.NoAsset).latestVersion)

        val noPocket = release(tag = "v0.1.0", assets = listOf(ReleaseAsset("procraft-0.1.0-android-arm64.apk", 1, "https://example.test/f.apk")))
        // older than the installed full build: up to date, not a missing asset
        assertTrue(decideUpdate(noPocket, "0.2.0", UpdateFlavor.FULL) is UpdateCheck.UpToDate)
        // Pocket's tag fallback (0.1.0) is newer than Pocket 0.0.1-alpha but has no Pocket APK
        assertTrue(decideUpdate(noPocket, "0.0.1-alpha", UpdateFlavor.POCKET) is UpdateCheck.NoAsset)
    }

    @Test
    fun refusesDraftsPreReleasesAndUnreadableTags() {
        assertTrue(decideUpdate(release(prerelease = true), "0.1.0", UpdateFlavor.FULL) is UpdateCheck.Unusable)
        assertTrue(decideUpdate(release(draft = true), "0.1.0", UpdateFlavor.FULL) is UpdateCheck.Unusable)
        val assets = listOf(ReleaseAsset("procraft-0.0.1-android-arm64.apk", 1, "https://example.test/a.apk"))
        assertTrue(decideUpdate(release(tag = "nightly", assets = assets), "0.1.0", UpdateFlavor.FULL) is UpdateCheck.Unusable)
    }

    @Test
    fun anUnreadableInstalledVersionIsOfferedTheValidRelease() {
        val check = decideUpdate(release(), "development", UpdateFlavor.FULL)
        assertTrue(check is UpdateCheck.Available)
    }

    @Test
    fun parsesPublishedDates() {
        assertEquals(1_797_329_730_000L, parsePublishedAt("2026-12-15T10:15:30Z"))
        assertEquals(1_797_329_730_000L, parsePublishedAt("2026-12-15T12:15:30+02:00"))
        assertNull(parsePublishedAt(""))
        assertNull(parsePublishedAt(null))
        assertNull(parsePublishedAt("yesterday"))
    }

    @Test
    fun formatsSizesSpeedsAndProgress() {
        assertEquals("0 B", formatBytes(0))
        assertEquals("512 B", formatBytes(512))
        assertEquals("2 KB", formatBytes(2048))
        assertEquals("1.5 MB", formatBytes(1_572_864))
        assertEquals("2.00 GB", formatBytes(2L * 1024 * 1024 * 1024))
        assertEquals("512 B/s", formatSpeed(512))
        assertEquals("2 KB/s", formatSpeed(2048))
        assertEquals("1.50 MB/s", formatSpeed(1_572_864))
        assertEquals("0 B", formatBytes(-1))
        assertEquals(0, percentOf(0, 100))
        assertEquals(50, percentOf(50, 100))
        assertEquals(100, percentOf(120, 100))
        assertEquals(0, percentOf(50, 0))
        assertEquals("ProCraft-0.2.0-beta.apk", apkFileName("0.2.0-beta"))
        assertEquals("ProCraft-1_2.apk", apkFileName("1/2"))
        assertEquals("ProCraft-update.apk", apkFileName(""))
    }

    @Test
    fun releaseInfoSurvivesMissingOptionalFields() {
        val minimal = ReleaseInfo(tagName = "v1.0.0")
        val check = decideUpdate(
            minimal.copy(assets = listOf(ReleaseAsset("procraft-1.0.0-android-arm64.apk", 1, "https://example.test/a.apk"))),
            "0.9.0",
            UpdateFlavor.FULL,
        )
        assertTrue(check is UpdateCheck.Available)
        val update = (check as UpdateCheck.Available).update
        assertEquals("v1.0.0", update.releaseName)
        assertNull(update.sha256)
        assertNull(update.publishedAtMs)
        assertTrue(update.notes.isEmpty)
        assertNotNull(update.downloadUrl)
    }
}
