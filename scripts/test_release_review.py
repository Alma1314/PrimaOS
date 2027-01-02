import unittest
from unittest.mock import patch
from pathlib import Path

import release_review as review


class ReviewTests(unittest.TestCase):
    def test_shared_text_requires_matching_revision_and_path(self):
        root = dict(id='bootloader@0.11.17', repository='https://github.com/rust-osdev/bootloader',
                    declared_license='MIT OR Apache-2.0', archive='parent.crate',
                    vcs=dict(git=dict(sha1='ec8a8b4b59bd94f3c0280adc1bcdae530251b003'), path_in_vcs=''))
        files = {'notices/bootloader-0.11.17/LICENSE-' + k: k.encode() for k in ('MIT', 'APACHE')}
        root['notice_texts'] = {n: review.bundle.identity(data) for n, data in files.items()}
        child = dict(root, id='bootloader_api@0.11.17', vcs=dict(root['vcs'], path_in_vcs='api'))
        manifest = dict(packages=[root, child], notice_text_gaps=[child['id']])
        self.assertEqual(review.supplements(manifest, files)[1], files)
        for change in (dict(path_in_vcs='other'), dict(git=dict(sha1='0' * 40))):
            with patch.dict(child['vcs'], change):
                self.assertEqual(review.supplements(manifest, files), ({}, {}))

    def test_authors_filename_alone_is_insufficient(self):
        p = dict(id='r-efi@6.0.0', archive='archive')
        with patch.object(review.bundle, 'tar_members', return_value={'r-efi-6.0.0/AUTHORS': (None, b'name')}):
            self.assertEqual(review.supplements(dict(packages=[p], notice_text_gaps=[p['id']]),
                                                {'archive': b''}), ({}, {}))

    def test_mixed_candidates_rejected(self):
        with patch.object(Path, 'read_bytes', return_value=b''), \
                patch.object(review.bundle, 'verify', return_value=dict(source=dict(revision='a'))), \
                patch.object(review.bundle, 'verify_artifacts'), \
                patch.object(review.cargo, 'verify', return_value=dict(source=dict(revision='b'))):
            with self.assertRaisesRegex(ValueError, 'one clean candidate'):
                review.review(Path(), Path(), Path())
