"""検査のために zip を展開する。使い方: unzip_safe.py 置き場所 file.zip…"""
import pathlib, sys, zipfile
for i, f in enumerate(sys.argv[2:]):
    with zipfile.ZipFile(f) as z:
        if (b := z.testzip()): sys.exit(f"壊れています / damaged: {f}: {b}")
        z.extractall(pathlib.Path(sys.argv[1]) / str(i))  # 外へ出る名前は zipfile が取り除く
