#!/usr/bin/env python3
"""The release credits tool: what ships gets credited, what does not does not."""
import json
import pathlib
import shutil
import tempfile
import unittest
from unittest.mock import patch

import generated_addons
import release_credits


class ReleaseCreditsTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = pathlib.Path(self.temp.name)
        self.repo = self.root / 'repo'
        self.content = self.root / 'content'
        (self.repo / 'packages').mkdir(parents=True)
        (self.repo / 'crates' / 'addon-import' / 'ports' / 'tool_example').mkdir(parents=True)
        (self.repo / 'crates' / 'addon-import' / 'ports' / 'tool_example' / 'entry.json').write_text(
            json.dumps({'addon': 'Tool_Example', 'port': 2843}), encoding='utf-8')
        (self.repo / 'packages' / 'default-addons.json').write_text(json.dumps({'schema_version': 3, 'addons': [
            {'id': 'original_one', 'enabled': True, 'original': {
                'addon': 'Tool_Example', 'title': 'Example Tool', 'authors': ['A. Uthor'],
                'version': '1.0.0', 'sha256': ['ab' * 32]}},
            {'id': 'generated_one', 'generated': 'npc-reactions'},
            {'id': 'not_shipped', 'original': {
                'addon': 'Gone_Addon', 'title': 'Gone Add-On', 'authors': ['Nobody'],
                'version': '1.0.0', 'sha256': ['cd' * 32]}}]}), encoding='utf-8')
        # The content ships the first two Add-Ons; only the original is on.
        # The generated one ships co-located (docs/modding/co-located-addons.md):
        # its manifest and attribution receipt live in the content component.
        (self.content / 'addons' / 'original_one').mkdir(parents=True)
        (self.content / 'addons' / 'generated_one' / 'content').mkdir(parents=True)
        (self.content / 'addons' / 'generated_one' / 'content' / 'package.json').write_text(
            json.dumps({'name': 'Generated One', 'authors': ['G. En']}), encoding='utf-8')
        (self.content / 'packages.json').write_text(json.dumps({'schema_version': 1, 'packages': [
            {'id': 'original_one', 'version': '1', 'side': 'shared', 'dir': 'addons/original_one'}]}),
            encoding='utf-8')
        self.credits = self.root / 'CREDITS.md'

    def test_credits_name_every_shipped_addon(self):
        with patch.object(generated_addons, 'recipe_hash', return_value='ef' * 32):
            self.assertIsNotNone(release_credits.write_credits(self.content, self.credits, self.repo))
            release_credits.check_credits(self.content, self.credits, self.repo)
        text = self.credits.read_text(encoding='utf-8')
        self.assertIn(f'**Example Tool** by A. Uthor (Tool_Example, sha256 {"ab" * 32}, port 2843; on at start)', text)
        self.assertIn('**Generated One**: generated recipe npc-reactions', text)
        self.assertIn('content/addons/generated_one/content/npc-reactions-generated.json', text)
        # An Add-On the content does not carry is not credited.
        self.assertNotIn('Gone Add-On', text)
        self.assertNotIn('Nobody', text)

    def test_addons_nested_under_carrier_folders_still_ship(self):
        # The content tree groups Add-Ons into carrier folders; a folder
        # that ships at any depth under addons/ is still credited.
        carrier = self.content / 'addons' / 'misc-pack'
        carrier.mkdir(parents=True)
        for name in ('original_one', 'generated_one'):
            shutil.move(str(self.content / 'addons' / name), str(carrier / name))
        with patch.object(generated_addons, 'recipe_hash', return_value='ef' * 32):
            self.assertIsNotNone(release_credits.write_credits(self.content, self.credits, self.repo))
            release_credits.check_credits(self.content, self.credits, self.repo)
        text = self.credits.read_text(encoding='utf-8')
        self.assertIn(f'**Example Tool** by A. Uthor (Tool_Example, sha256 {"ab" * 32}, port 2843; on at start)', text)
        self.assertIn('**Generated One**: generated recipe npc-reactions', text)
        # The receipt the credits name is where the Add-On actually ships.
        self.assertIn('content/addons/misc-pack/generated_one/content/npc-reactions-generated.json', text)
        # An Add-On the content does not carry is not credited, nested or not.
        self.assertNotIn('Gone Add-On', text)

    def test_credits_missing_an_author_fail_the_check(self):
        with patch.object(generated_addons, 'recipe_hash', return_value='ef' * 32):
            release_credits.write_credits(self.content, self.credits, self.repo)
        self.credits.write_text(self.credits.read_text(encoding='utf-8').replace('A. Uthor', 'Someone'),
                                encoding='utf-8')
        with patch.object(generated_addons, 'recipe_hash', return_value='ef' * 32):
            with self.assertRaises(SystemExit):
                release_credits.check_credits(self.content, self.credits, self.repo)

    def test_a_release_without_addons_needs_no_credits(self):
        shutil.rmtree(self.content / 'addons' / 'original_one')
        shutil.rmtree(self.content / 'addons' / 'generated_one')
        with patch.object(generated_addons, 'recipe_hash', return_value='ef' * 32):
            self.assertIsNone(release_credits.write_credits(self.content, self.credits, self.repo))
        self.assertFalse(self.credits.exists())
        with patch.object(generated_addons, 'recipe_hash', return_value='ef' * 32):
            release_credits.check_credits(self.content, self.credits, self.repo)
            self.credits.write_text('unnecessary', encoding='utf-8')
            with self.assertRaises(SystemExit):
                release_credits.check_credits(self.content, self.credits, self.repo)


if __name__ == '__main__':
    unittest.main()
