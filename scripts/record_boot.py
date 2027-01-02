"""Record file inputs of a captured xtask QEMU invocation before spawn."""
import json
from pathlib import Path
import sys

import ci


def capture(root, argv):
    inputs = []
    for index, option in enumerate(argv):
        if option not in ('-drive', '-kernel', '-initrd'):
            continue
        if index + 1 == len(argv):
            raise ValueError(f'missing {option} argument')
        value = argv[index + 1]
        if option == '-drive':
            # xtask always puts file last and never escapes commas.
            value = value.partition(',file=')[2]
            if not value or ',' in value:
                raise ValueError('unsupported QEMU drive syntax')
        source = Path(value).absolute()
        path = source.relative_to(root / 'target')
        if '..' in path.parts or source.resolve() != source or not source.is_file() or not source.stat().st_size:
            raise ValueError(f'invalid QEMU input: {source}')
        inputs.append(dict(option=option, path='target/' + path.as_posix(),
                           size=source.stat().st_size, sha256=ci.digest(source)))
    if not any(item['option'] in ('-drive', '-kernel') for item in inputs):
        raise ValueError('missing QEMU boot input')
    ci.retain_artifacts(root, inputs)
    return inputs


if __name__ == '__main__':
    files = capture(ci.ROOT, sys.argv[1:])
    print(json.dumps(files))
