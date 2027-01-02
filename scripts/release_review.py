"""Bind supplementary notice candidates to verified local CI and Cargo evidence."""
import argparse
import json
from pathlib import Path

import package_cargo_materials as cargo
import package_evidence as bundle


def supplements(manifest, files):
    packages = {p['id']: p for p in manifest['packages']}
    root = packages.get('bootloader@0.11.17')
    paths = {'bootloader_api@0.11.17': 'api', 'bootloader-boot-config@0.11.17': 'common/config'}
    sources = {}
    texts = {}
    for key in manifest['notice_text_gaps']:
        p = packages[key]
        if key in paths and root:
            git = {'sha1': 'ec8a8b4b59bd94f3c0280adc1bcdae530251b003'}
            if not (root['repository'] == p['repository'] == 'https://github.com/rust-osdev/bootloader'
                    and root['declared_license'] == p['declared_license'] == 'MIT OR Apache-2.0'
                    and root['vcs'] == dict(git=git, path_in_vcs='')
                    and p['vcs'] == dict(git=git, path_in_vcs=paths[key])):
                continue
            names = ['notices/bootloader-0.11.17/LICENSE-' + kind for kind in ('MIT', 'APACHE')]
            if all(n in root['notice_texts'] and files[n].strip() for n in names):
                sources[key] = dict(origin=root['archive'], vcs=p['vcs'], files=names)
                texts.update({n: files[n] for n in names})
        elif key == 'r-efi@6.0.0':
            name = 'r-efi-6.0.0/AUTHORS'
            data = bundle.tar_members(files[p['archive']], source=True)[name][1]
            if bundle.digest(data) == 'd027e91dbc9cdbb2f1190068e498bd6b61cff022b6a032b191021ba658d96111':
                sources[key] = dict(origin=p['archive'], files=['notices/' + name])
                texts['notices/' + name] = data
    return sources, texts


def review(repo, directory, cache):
    evidence = directory / 'evidence.tar.gz'
    materials = directory / 'cargo.tar.gz'
    identities = {p.name: bundle.identity(p.read_bytes()) for p in (evidence, materials)}
    ci = bundle.verify(repo, evidence, boot_cache=cache)
    count = bundle.verify_artifacts(ci, cache)
    locked = cargo.verify(repo, materials)
    if ci['source'] != locked['source'] or ci['source']['dirty']:
        raise ValueError('expected one clean candidate')
    raw = materials.read_bytes()
    if (bundle.identity(raw) != identities[materials.name]
            or bundle.identity(evidence.read_bytes()) != identities[evidence.name]):
        raise ValueError('input packages changed during review')
    files = {n: data for n, (_, data) in bundle.tar_members(raw).items()}
    sources, texts = supplements(locked, files)
    gaps = sorted(set(locked['notice_text_gaps']) - sources.keys())
    report = dict(schema_version=1, kind='prima-local-release-review', source=ci['source'],
                  inputs=identities, group_end_records=count, supplementary_candidates=sources,
                  unresolved_cargo_texts=gaps, pending_binary_materials=ci['pending_binary_materials'],
                  binary_images_included=False, image_release_eligible=False,
                  texts={n: bundle.identity(data) for n, data in texts.items()})
    texts['review.json'] = bundle.encoded(report)
    return texts


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    parser.add_argument('--cache', type=Path, default=Path('target/ci-artifacts'))
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--output', type=Path)
    mode.add_argument('--verify', type=Path)
    args = parser.parse_args()
    expected = review(Path.cwd(), args.directory, args.cache)
    if args.verify:
        actual = bundle.tar_members(args.verify.read_bytes())
        if {n: data for n, (_, data) in actual.items()} != expected:
            parser.error('review differs from verified inputs')
    else:
        bundle.publish(expected, args.output)
    print('image_release_eligible=false unresolved_cargo_texts=',
          json.loads(expected['review.json'])['unresolved_cargo_texts'])


if __name__ == '__main__':
    main()
