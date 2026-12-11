"""Builds crates/duelnote-battle/data/species-names.tsv from PokeAPI's open
data (BSD 3-Clause): each line is the English species name, then its name in
every other game language. Its licence is kept beside it as
species-names.LICENSE and ships with the packages.

Usage: python3 tools/species-names.py <dir with pokemon_species_names.csv>
"""

import csv
import sys
from pathlib import Path

# PokeAPI language ids: Japanese (kana and kanji), Korean, Chinese (both
# scripts), French, German, Spanish, Italian. English is 9.
OTHERS = [1, 11, 3, 4, 12, 5, 6, 7, 8]
ENGLISH = 9

names: dict[int, dict[int, str]] = {}
with open(Path(sys.argv[1]) / "pokemon_species_names.csv", encoding="utf-8") as f:
    for row in csv.DictReader(f):
        names.setdefault(int(row["pokemon_species_id"]), {})[int(row["local_language_id"])] = row["name"]

out = Path(__file__).resolve().parent.parent / "crates/duelnote-battle/data/species-names.tsv"
with open(out, "w", encoding="utf-8") as f:
    f.write("# Species names in each game language. Source and licence: species-names.LICENSE.\n")
    for species in sorted(names):
        by_lang = names[species]
        english = by_lang[ENGLISH]
        others = []
        for lang in OTHERS:
            name = by_lang.get(lang)
            if name and name != english and name not in others:
                others.append(name)
        f.write("\t".join([english, *others]) + "\n")
