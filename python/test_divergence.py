"""Games which once exposed a difference between the Blood and Rust engines."""
import unittest

from compare_live import compare

GAMES = [
    1488, 3423, 100336, 104651, 104900, 105130, 105867, 107030, 110032, 115589, 115654, 116002, 116325, 117162,
    122365, 123407, 123524, 125589, 133915, 134363, 134818, 135148, 137937, 138126, 138564, 141260, 141815, 142326,
    146035, 146102, 146566, 146802, 148879, 150670, 151367, 153315, 153876, 154886, 158746, 159627, 162819, 163559,
    165843, 172899, 176505, 176988, 183336, 183349, 503675, 504992, 507643, 510986, 511881, 513048, 516263, 517335,
    517691, 519375, 519641, 520699, 522112, 525406, 526389, 526776, 528012, 531426, 533780, 534949, 535059, 536608,
    537333, 537672, 542101, 544861, 544910, 545945, 548538, 550206, 550213, 551549, 557961, 558673, 559409, 559747,
    561997, 562711, 563159, 563776, 566965, 567779,
    2002175, 3078228, 3103084, 3115516, 3138923, 5018179, 5033259, 5104525, 5109917, 5133109, 5152726, 6024225,
    7025634, 7070168, 7168455, 8228803,
]
# (seed, decision). The error was in reading or writing the live JSON.
POSITIONS = [
    (30000, 93), (30005, 13), (30009, 60), (30015, 60), (30028, 93), (30033, 65), (30050, 74), (30162, 73),
    (30392, 78), (40816, 89), (41125, 74), (45258, 64), (45869, 71), (71668, 53),
]
# Play resumed from the live JSON and went a different way.
RESUMED = [200002, 200007, 200011, 200013, 200038, 200041, 200106, 200130, 206265, 207706, 213373, 214454]


class Divergence(unittest.TestCase):
    maxDiff = None

    def test_past_games(self):
        jobs = [(mode, seed, None) for seed in GAMES for mode in ("legal", "custom")]
        self.assertEqual(compare(jobs), [])

    def test_past_live_positions(self):
        self.assertEqual(compare([("live", *row) for row in POSITIONS]), [])

    def test_fresh_live_positions(self):
        self.assertEqual(compare([("live", seed, None) for seed in range(300)]), [])

    def test_resumed_games(self):
        self.assertEqual(compare([("resume", seed, None) for seed in [*RESUMED, *range(100)]]), [])


if __name__ == "__main__":
    unittest.main()
