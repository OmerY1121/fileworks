"""Check the unsigned submission against Fileonaut's Partner Center identity."""
import base64
import hashlib
import json
from pathlib import Path
import struct
import sys
import xml.etree.ElementTree as ET
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
PFN = 'OmerY1121.Fileonaut_kh203kwrgt64p'
SID = 'S-1-15-2-223766849-3096700654-278812924-2155507181-2360731906-4267845282-2579183607'
LOGOS = {'Assets/StoreLogo.png': 50, 'Assets/Square44x44Logo.png': 44, 'Assets/Square150x150Logo.png': 150}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def family(name, publisher):
    code = hashlib.sha256(publisher.encode('utf-16le')).digest()[:8]
    bits = f'{int.from_bytes(code, "big"):064b}0'
    alphabet = '0123456789abcdefghjkmnpqrstvwxyz'
    return name + '_' + ''.join(alphabet[int(bits[i:i + 5], 2)] for i in range(0, 65, 5))


def check_identity(raw):
    doc = ET.fromstring(raw)
    identity = doc.find('{*}Identity')
    version = (ROOT / 'VERSION').read_text().strip() + '.0'
    require(identity.get('Version') == version, 'Unexpected Store version')
    require(identity.get('ProcessorArchitecture') == 'x64', 'Wrong architecture')
    pfn = family(identity.attrib['Name'], identity.attrib['Publisher'])
    require(pfn == PFN, 'Publisher or package name differs from Partner Center')
    hashed = hashlib.sha256(pfn.lower().encode('utf-16le')).digest()
    sid = 'S-1-15-2-' + '-'.join(map(str, struct.unpack('<7I', hashed[:28])))
    require(sid == SID, 'Package SID differs from Partner Center')
    config = json.loads((ROOT / 'desktop/src-tauri/store.conf.json').read_text())
    require(doc.findtext('{*}Properties/{*}PublisherDisplayName') ==
            config['bundle']['publisher'] == 'OmerY1121', 'Wrong publisher name')
    require(doc.findtext('{*}Properties/{*}DisplayName') == 'Fileonaut', 'Wrong product')
    apps = doc.findall('{*}Applications/{*}Application')
    require(len(apps) == 1 and apps[0].get('Executable') == 'Fileonaut.exe', 'Wrong app')
    require([x.get('Name') for x in doc.findall('{*}Capabilities/*')] == ['runFullTrust'],
            'Unexpected capability')
    require({x.get('Language') for x in doc.findall('{*}Resources/*')} ==
            {'en-US', 'tr-TR'}, 'Missing language')
    return pfn


def check_package(path):
    with ZipFile(path) as z:
        expected = {'AppxManifest.xml', 'AppxBlockMap.xml', '[Content_Types].xml',
                    'Fileonaut.exe', *LOGOS}
        require(len(z.namelist()) == len(expected) and set(z.namelist()) == expected,
                'Unexpected MSIX contents: ' + str(set(z.namelist()) ^ expected))
        require(z.testzip() is None, 'Invalid ZIP checksum')
        check_identity(z.read('AppxManifest.xml'))
        for name, size in LOGOS.items():
            data = z.read(name)
            require(data.startswith(b'\x89PNG\r\n\x1a\n') and
                    struct.unpack('>II', data[16:24]) == (size, size), name)
        binary = z.read('Fileonaut.exe')
        offset = struct.unpack_from('<I', binary, 60)[0]
        require(binary[:2] == b'MZ' and binary[offset:offset + 6] == b'PE\0\0\x64\x86',
                'Missing x64 executable')
        blocks = ET.fromstring(z.read('AppxBlockMap.xml'))
        require(blocks.attrib['HashMethod'].endswith('#sha256'), 'Expected SHA-256')
        seen = set()
        for entry in blocks.findall('{*}File'):
            name = entry.attrib['Name'].replace('\\', '/')
            raw = z.read(name)
            require(name not in seen and len(raw) == int(entry.attrib['Size']), name)
            seen.add(name)
            actual = [base64.b64encode(hashlib.sha256(raw[i:i+65536]).digest()).decode()
                      for i in range(0, len(raw), 65536)]
            require(actual == [b.attrib['Hash'] for b in entry.findall('{*}Block')],
                    'Block map mismatch: ' + name)
        require(seen == expected - {'[Content_Types].xml', 'AppxBlockMap.xml'}, 'Block coverage')
    print('Validated MSIX', path.name, hashlib.sha256(path.read_bytes()).hexdigest())


if __name__ == '__main__':
    print('Partner Center package family:', check_identity(Path(__file__).with_name('AppxManifest.xml').read_bytes()))
    if len(sys.argv) == 2:
        check_package(Path(sys.argv[1]))
