"""Fixed-palette source identity, the co-located verifier, and the deferred bundle boundary."""
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import addon_bundle
import build_map_ambience
import generated_addons


class Palette(unittest.TestCase):
    def test_released_baseline_is_preserved_and_a_changed_cache_is_refused(self):
        # Identity contract only; the actual four OGGs get decoded/native checks.
        with tempfile.TemporaryDirectory() as folder:
            cache = Path(folder)
            original = b'pinned released loop'
            (cache/'v042-fridge-loop.ogg').write_bytes(original)
            row = {'released_loop': {'input': 'v042-fridge-loop.ogg',
                                    'input_sha256': build_map_ambience.sha(original)}}
            raw, processing = build_map_ambience.released_clip(row, cache)
            self.assertEqual(raw, original)
            self.assertFalse(processing['lossy_reencoding'])
            (cache/'v042-fridge-loop.ogg').write_bytes(b'changed cache')
            with self.assertRaisesRegex(ValueError, 'differs from pinned'):
                build_map_ambience.released_clip(row, cache)

    def test_colocated_package_verifies_and_the_pinned_bundle_flow_fails_closed(self):
        # Synthetic file-integrity fixture, not source recording fidelity.
        # The builder writes one co-located Add-On (addon.json + content/ +
        # server/, docs/modding/co-located-addons.md). addon_bundle.py's bytes
        # are pinned by importer_hash(), so teaching it the co-located layout
        # is deferred with the import receipts; until then the release flow
        # fails closed instead of carrying the recipe's output.
        with tempfile.TemporaryDirectory() as folder:
            bundle=Path(folder)
            out=bundle/'addons/map_ambience'
            content=out/'content'
            server=out/'server'
            (content/'assets/clips').mkdir(parents=True)
            server.mkdir(parents=True)
            (out/'addon.json').write_text(json.dumps({'schema_version':1,'content':'content','server':'server'}))
            here=build_map_ambience.HERE
            (content/'package.json').write_bytes((here/'package.json').read_bytes())
            (server/'package.json').write_bytes((here/'rules-package.json').read_bytes())
            for name in ['behaviour.json','ambience.rhai']:
                (server/name).write_bytes((here/name).read_bytes())
            palette,selected=build_map_ambience.selection()
            (server/'palette.rhai').write_text(build_map_ambience.policy(palette))
            registry=json.loads((here/'source-approvals.json').read_text())
            clips=[]
            sounds={}
            for key,row in selected.items():
                raw=b'synthetic file-integrity sample'
                name=build_map_ambience.clip_file(row)
                (content/'assets/clips'/name).write_bytes(raw)
                clips.append(dict(row,file='assets/clips/'+name,processed_sha256=build_map_ambience.sha(raw),
                                  source_approval=build_map_ambience.approval_receipt(registry,row['input_sha256'])))
                sounds['map_ambience:'+key]=build_map_ambience.sound_definition(row)
            (content/'assets/weapons.json').write_text(json.dumps({'schema_version':5,'id':'map_ambience','sounds':sounds}))
            files=lambda p:{f.relative_to(p).as_posix():build_map_ambience.sha(f.read_bytes()) for f in p.rglob('*') if f.is_file() and f.name!='map-ambience-generated.json'}
            receipt={'schema_version':1,'audition_only':False,
                     'recipe_sha256':generated_addons.recipe_hash(build_map_ambience.REPO,'map-ambience'),
                     'clips':clips,'maps':palette['maps'],'files':files(content),'rules_files':files(server),
                     'upstream_source_credits':build_map_ambience.upstream_credits(registry)}
            (content/'map-ambience-generated.json').write_text(json.dumps(receipt))
            self.assertEqual(build_map_ambience.problems(build_map_ambience.REPO,out),[])
            self.assertEqual({v['kind'] for v in json.loads((content/'package.json').read_text())['provides']},{'weapons'})
            # A self-consistent file receipt cannot silently turn the fridge
            # into an omnipresent room loop by deleting its authored distances.
            sounds['map_ambience:fridge-loop'].pop('spatial')
            (content/'assets/weapons.json').write_text(json.dumps({'schema_version':5,'id':'map_ambience','sounds':sounds}))
            receipt['files']=files(content)
            (content/'map-ambience-generated.json').write_text(json.dumps(receipt))
            self.assertIn('spatial/context policy',';'.join(build_map_ambience.problems(build_map_ambience.REPO,out)))
            # The pinned bundle flow still reads split folders: it fails
            # closed on the co-located shape instead of carrying it.
            spec={'id':'map_ambience','generated':'map-ambience','enabled':True}
            self.assertTrue(addon_bundle.problems(out,spec,build_map_ambience.REPO),
                            'the deferred bundle flow must flag the co-located Add-On')
            (bundle/'CREDITS.md').write_text('Map Ambience: map-ambience-generated.json\n')
            with patch.object(addon_bundle,'read_list',return_value=[spec]):
                with self.assertRaises(SystemExit):
                    addon_bundle.default_sources(build_map_ambience.REPO,bundle)
            # The pre-merge shape is rejected too: without the layout
            # descriptor there is nothing for the verifier to check.
            (out/'addon.json').unlink()
            self.assertIn('Incomplete',';'.join(build_map_ambience.problems(build_map_ambience.REPO,out)))

    def test_only_two_user_bases_storm_and_fridge_are_active(self):
        palette,clips=build_map_ambience.selection()
        self.assertEqual(len(palette['maps']),21)
        self.assertEqual(set(clips),{'indoor-base','outdoor-base','rain','fridge-loop'})
        self.assertEqual(clips['indoor-base']['source_id'],'user-edit:indoor-base')
        self.assertEqual(clips['outdoor-base']['source_id'],'user-supplied:outdoor-base')
        self.assertEqual(clips['outdoor-base']['input_sha256'],
                         '3c251ff8d582420f4598ff1bce6889b140959bde4a479cb26f416b18a4ae82a9')
        self.assertNotIn('released_loop',clips['outdoor-base'],
                         'the new WAV must replace, not retune, the old outdoor recording')
        self.assertIn('released_loop',clips['indoor-base'])
        for key in ['indoor-base','outdoor-base']:
            self.assertTrue(clips[key]['user_edit'])

    def test_local_fridge_retains_evidenced_position_and_no_listener_environment_gate(self):
        palette, clips=build_map_ambience.selection()
        local_maps=[m for m in palette['maps'] if m['locals']]
        self.assertEqual({m['name'] for m in local_maps},{'Kitchen','Kitchen - Dark'})
        for m in local_maps:
            self.assertEqual(m['locals'][0]['at'],[-382.75,170.284,288.171])
            self.assertEqual(m['locals'][0]['evidence']['material'],'FRIDGE1')
        sound=build_map_ambience.sound_definition(clips['fridge-loop'])
        self.assertEqual(sound['spatial'],{'reference_distance':45.0,'max_distance':270.0})
        self.assertNotIn('environment',sound,'local fridge follows actual distance/obstruction on either side of a room')
        self.assertTrue(sound['music'] and sound['looping'],'local loop uses existing streaming path')
        self.assertEqual(build_map_ambience.sound_definition(clips['indoor-base'])['environment'],'interior')

    def test_all_nonstorm_maps_pair_user_contexts_without_random_layers(self):
        palette,clips=build_map_ambience.selection()
        storm=[]
        for m in palette['maps']:
            self.assertFalse(m['details'])
            self.assertFalse(m['anchors'])
            if m['name']=='Slate Storm Revised':
                storm.append(m)
                self.assertEqual(m['beds'],['rain'])
            else:
                self.assertEqual(m['beds'],['indoor-base','outdoor-base'])
                self.assertEqual({build_map_ambience.sound_definition(clips[key])['environment'] for key in m['beds']},{'interior','exterior'})
        self.assertEqual(len(storm),1)

    def test_audition_marker_is_rejected_by_public_generated_recipe_dispatch(self):
        with tempfile.TemporaryDirectory() as folder:
            p=Path(folder)
            (p/'addon.json').write_text(json.dumps({'schema_version':1,'content':'content','server':'server'}))
            (p/'content').mkdir()
            (p/'content'/'map-ambience-generated.json').write_text(json.dumps({'audition_only':True}))
            self.assertEqual(generated_addons.problems(build_map_ambience.REPO,p,'map-ambience'),
                             ['Private ambience audition is not a shipping-approved package'])


if __name__ == '__main__':
    unittest.main()
