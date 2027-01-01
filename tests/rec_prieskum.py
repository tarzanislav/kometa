"""Dočasný prieskum: nástroje na prevod modelov."""
import subprocess
subprocess.run(r"""git clone -q https://github.com/handy-computer/transcribe.cpp /tmp/t && cd /tmp/t && git checkout -q fcdf11ce393741db1bf7a84c9d3b6d74c6684866
echo @@W; cat scripts/convert-whisper.py; echo @@E; ls scripts/envs scripts/envs/whisper scripts/envs/parakeet; cat scripts/envs/whisper/pyproject.toml scripts/envs/parakeet/pyproject.toml
echo @@Q; ls tools tools/*; find tools -iname '*quantize*' -name '*.cpp' -exec cat {} + | head -250; echo @@P; grep -n 'PROFILES' -A60 scripts/convert-parakeet.py | head -150; grep -n 'kinit\|slovak' -ri scripts docs | head
df -h / /mnt; nproc; free -m; lscpu | grep Model; which ffmpeg espeak-ng
cd /tmp; curl -sL -A kometa-meranie -o g.ogg https://upload.wikimedia.org/wikipedia/commons/b/b6/Wikipedia_guitar_solo.ogg; curl -sL -A kometa-meranie -o h.wav https://upload.wikimedia.org/wikipedia/commons/8/89/Audio_files_of_spanish_guitar_chords_11.wav; sha1sum g.ogg h.wav; sha256sum g.ogg h.wav
R=https://huggingface.co/datasets/google/fleurs/resolve/70bb2e84b976b7e960aa89f1c648e09c59f894dd/data
curl -sL $R/cs_cz/test.tsv -o cs.tsv; curl -sL $R/sk_sk/test.tsv -o sk.tsv; sha256sum *.tsv; head -3 cs.tsv; wc -l *.tsv; cut -f1 cs.tsv | sort -u | wc -l; cut -f1 sk.tsv | sort -u | wc -l
curl -sL $R/sk_sk/audio/test.tar.gz -o sk.tgz; tar xzf sk.tgz; f=$(ls test/*.wav | head -1); file $f""", shell=True, executable="/bin/bash")
