"""Recipe verification and the deferred bundle flow, without downloaded recordings.

The builder writes one co-located Add-On (content/ + server/ in one
addon.json folder), which the recipe verifier checks. The bundle tooling
(addon_bundle.py, whose bytes importer_hash() pins) still reads split
folders, so teaching it the co-located layout is deferred with the import
receipts; until then the release flow fails closed instead of carrying the
recipe's output.
"""
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

import addon_bundle
import generated_addons


class GeneratedBundleTests(unittest.TestCase):
    def setUp(self):
        self.scratch = tempfile.TemporaryDirectory()
        self.addCleanup(self.scratch.cleanup)
        base = Path(self.scratch.name)
        self.repo = base / 'repo'
        self.bundle = base / 'bundle'
        self.addon = {'id': 'npc_popculture', 'generated': 'npc-reactions'}
        for name in generated_addons.RECIPES['npc-reactions']['inputs']:
            self.write(self.repo / name, 'fixture\n')
        self.write(self.repo / 'packages/default-addons.json', {'schema_version': 3, 'addons': [self.addon]})
        sha = hashlib.sha256(b'synthetic sample').hexdigest()
        self.write(self.repo / 'tools/npc_reactions/catalog.json', {'clips': [{'id': 'one', 'sha256': sha}]})
        # The co-located Add-On the builder writes: the recipe verifier's subject.
        self.merged = base / 'merged' / 'npc_popculture'
        self.write(self.merged / 'addon.json', {'schema_version': 1, 'content': 'content', 'server': 'server'})
        self.write(self.merged / 'content/package.json', {'schema_version': 1, 'id': 'npc_popculture',
                   'name': 'NPC reactions', 'version': '1.0.0', 'api': 1,
                   'companions': ['npc_popculture_rules'], 'provides': []})
        self.write(self.merged / 'server/package.json', {'schema_version': 1, 'id': 'npc_popculture_rules',
                   'version': '1.0.0', 'api': 1, 'dependencies': {'npc_popculture': '^1.0.0'}, 'provides': []})
        for name in ['behaviour.json', 'reactions.rhai']:
            self.write(self.merged / 'server' / name, 'fixture\n')
        self.write(self.merged / 'content/assets/clips/one.wav', 'synthetic sample')
        # The pre-merge split folders beside it: a stale shape the verifier
        # and the release flow both reject.
        self.split = self.bundle / 'addons/npc_popculture'
        self.rules = self.split.with_name('npc_popculture_rules')
        self.write(self.split / 'package.json', {'schema_version': 1, 'id': 'npc_popculture',
                   'name': 'NPC reactions', 'version': '1.0.0', 'api': 1,
                   'companions': ['npc_popculture_rules'], 'provides': []})
        self.write(self.rules / 'package.json', {'schema_version': 1, 'id': 'npc_popculture_rules',
                   'version': '1.0.0', 'api': 1, 'dependencies': {'npc_popculture': '^1.0.0'}, 'provides': []})
        for name in ['behaviour.json', 'reactions.rhai']:
            self.write(self.rules / name, 'fixture\n')
        self.write(self.split / 'assets/clips/one.wav', 'synthetic sample')
        # The generated policy files must equal the recipe's sources.
        for source, target in [('package.json', self.merged / 'content/package.json'),
                               ('rules-package.json', self.merged / 'server/package.json'),
                               ('behaviour.json', self.merged / 'server/behaviour.json'),
                               ('reactions.rhai', self.merged / 'server/reactions.rhai')]:
            self.write(self.repo / 'tools/npc_reactions' / source, target.read_text())
        self.write(self.merged / 'content/npc-reactions-generated.json', {
            'schema_version': 1, 'recipe_sha256': generated_addons.recipe_hash(self.repo, 'npc-reactions'),
            'clips': [{'id': 'one', 'sha256': sha, 'processed_sha256': sha}]})

    def write(self, path, value):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(value) if isinstance(value, (dict, list)) else value, encoding='utf-8')

    def test_recipe_verifier_accepts_the_colocated_addon_and_fails_closed(self):
        self.assertEqual(generated_addons.problems(self.repo, self.merged, 'npc-reactions'), [])
        self.write(self.merged / 'content/assets/clips/one.wav', 'corrupted')
        self.assertIn('changed', ';'.join(generated_addons.problems(self.repo, self.merged, 'npc-reactions')))
        self.write(self.repo / 'tools/npc_reactions/reactions.rhai', 'changed recipe')
        self.assertIn('predates', ';'.join(generated_addons.problems(self.repo, self.merged, 'npc-reactions')))
        # The bundle tooling still reads split folders (deferred pass, pinned
        # by importer_hash): it flags the co-located Add-On until then.
        self.assertTrue(addon_bundle.problems(self.merged, self.addon, self.repo))

    def test_release_flow_rejects_a_stale_split_folder_until_the_deferred_pass(self):
        # addon_bundle.py's bytes are pinned by importer_hash(), so teaching
        # it the co-located layout is deferred with the import receipts.
        # Until then the release flow fails closed on the pre-merge shape.
        self.assertTrue(generated_addons.problems(self.repo, self.split, 'npc-reactions'))
        with self.assertRaises(SystemExit):
            addon_bundle.default_sources(self.repo, self.bundle)


if __name__ == '__main__':
    unittest.main()
