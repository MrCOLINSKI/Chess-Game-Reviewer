# Regenerates web/assets/puzzles.tsv from https://database.lichess.org/lichess_db_puzzle.csv.zst
# Run from the repo root with that file saved as puz.csv.zst (needs `pip install zstandard`).
import csv, io, random, sys, zstandard, collections
PER_BUCKET = 460          # 100-pt rating buckets 500..2700 -> ~10k
random.seed(7)
buckets = collections.defaultdict(list)
with open("puz.csv.zst", "rb") as f:
    r = zstandard.ZstdDecompressor().stream_reader(f)
    rows = csv.DictReader(io.TextIOWrapper(r, encoding="utf-8"))
    for row in rows:
        rating = int(row["Rating"])
        if (int(row["Popularity"]) < 90 or int(row["NbPlays"]) < 2000
                or int(row["RatingDeviation"]) > 80 or not 500 <= rating < 2800):
            continue
        b = rating // 100
        lst = buckets[b]
        # reservoir sample per bucket
        lst.append(row) if len(lst) < PER_BUCKET else None
        if len(lst) >= PER_BUCKET:
            seen = buckets.setdefault(("n", b), [0]); seen[0] += 1
            j = random.randrange(PER_BUCKET + seen[0])
            if j < PER_BUCKET: lst[j] = row
out = []
for b in sorted(k for k in buckets if isinstance(k, int)):
    out += buckets[b]
out.sort(key=lambda r: int(r["Rating"]))
with open("web/assets/puzzles.tsv", "w") as f:
    for r in out:
        f.write("\t".join([r["PuzzleId"], r["FEN"], r["Moves"], r["Rating"], r["Themes"]]) + "\n")
print(len(out), "puzzles", {b: len(buckets[b]) for b in sorted(k for k in buckets if isinstance(k, int))})
