# Issue 01b text-core review

**Verdict: accept with fixes. 0 blockers, 3 major defects, 5 minor defects.** At 650e2d9 the compact block record changes parent selection on valid input. The performance runner can certify an unsuccessful command and misclassify the power mode. Ordinary-depth selection passed the independent model.

Scope was c3789f8 through 650e2d9 on macOS. I built with PATH=/opt/homebrew/opt/rustup/bin:$PATH cargo build --release. In commands below, S is the absolute path to target/release/sect, a contains one x byte, b contains x CR LF, and D is a temporary directory.

## Defects

| Severity | File and line | Reproduction, impact and fix |
|---|---|---|
| Major | src/text.rs:525 | In Python set k to 16,843,009 tab bytes and write b'root\n'+k+b'parent\n'+k+b' x\n'. Run "$S" --tab-width=255 -vp x FILE. Expected root LF and exit 0. Actual empty output and exit 1. Both indents saturate to the same u32, so the match selects the root. Preserve the full indentation in comparisons, with full-width storage or a lossless exceptional representation. |
| Major | scripts/gates.py:66 | Create a sparse 64 MiB D/cisco_1gb.cfg and an executable shell script that exits 2. Run python3 scripts/gates.py D --sect SCRIPT --only '(Cisco)' --runs 1. The dense gate reported Pass. Every exit status is discarded. The wc pipelines additionally hide the producer's failure; ab.py:22 also discards status. Validate the expected status of each process, including pipeline members, before recording a sample. |
| Major | scripts/gates.py:40 | Here pmset -g returned just the heading, while pmset -g custom showed the AC profile with lowpowermode 1. Running python3 scripts/gates.py D --only unused printed “Power mode: normal.” The parser recognizes only powermode 1 and classifies missing data as normal. Support the actual active setting and mark absolute gates indeterminate when the power state cannot be established. |
| Minor | src/sink.rs:109 | Run "$S" --line-buffered --until=x -c --no-filename - - with stdin/stdout pipes. Write and flush x LF, keep stdin open, and poll stdout. No count is available after 500 ms. Sending y LF and closing stdin releases both counts. Flush the completed count at end_file when line buffering is enabled. |
| Minor | src/lib.rs:163 | With nonblocking stdin containing complete lines followed by an unfinished line, merged output starts with the diagnostic, followed by the selected prefix. Section 5 requires the reverse. The probe below confirms continuation and suppression of the failed input's count. Flush the sink before reporting the read error and handle a flush error as an output failure. |
| Minor | src/text.rs:569 | For root LF followed by 512 lines of one space, 65,534 a bytes and LF, compare "$S" -pc Z with "$S" -vpc Z on piped stdin. Counts were 0 and 513. Child peak RSS via wait4 was 2.84 and 35.88 MiB. The inverted count retains the 32 MiB block even with no filters. B3 asks for no block-byte copies under -c. Count surviving records and save a filter-pass bit on ingestion when filters are supplied. |
| Minor | scripts/gates.py:124 | python3 scripts/gates.py D --sect /usr/bin/true --rg /missing --only 'Sparse literal' --runs 1 on the same sparse fixture printed Pass with the required rg ratio absent from the target. Report the ratio as unavailable and withhold a combined pass. |
| Minor | scripts/gates.py:185 | Selecting only the count RSS gate with --only '-p -c' prints an empty table. Both RSS rows depend on matching the -t row name. Evaluate the names independently and share the fixture-size calculation. |

Read-error reproducer, with S and the path to a exported as environment variables:

~~~python
import os, subprocess
for mode in ['-p', '-pc']:
    r, w = os.pipe()
    os.set_blocking(r, False)
    os.write(w, b'r\n x\npartial')
    p = subprocess.run([os.environ['S'], mode, '--no-filename', 'x', '-', os.environ['A']],
                       stdin=r, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    print(p.returncode, p.stdout)
    os.close(r)
    os.close(w)
~~~

Both return 2. With -p, the diagnostic ends in LF and the remaining bytes are r LF, space x LF, x. With -pc only the successful operand's count follows the diagnostic.

## Previous findings and spec rulings

| Item | Release check and result |
|---|---|
| O1, Astra regex | printf 'b\r\r\n' piped to "$S" '(?R)b$' and printf 'a\rb\n' piped to "$S" '(?R)^b' both return 1, empty output. Both also return 1 as --include filters. The committed model uses regex::bytes independently at tests/model.rs:105. |
| O2, closed stderr | Create a pipe, close its reader, then subprocess.run([S,'--bad'],stderr=w). Exit 2. |
| O3, pre-block blanks | Pipe 20,000,000 LF bytes to "$S" -p Z and "$S" -t Z. Each exited 1, empty, 2.77 MiB peak by wait4. With -vp and -vt plus --line-buffered, writing 128 LF bytes made the pipe readable before EOF. |
| O4, read failure | The probe above suppresses the failed count. "$S" -c x . missing a emitted only a:1 LF with status 2. Diagnostics included lowercase “is a directory” and omitted OS numbers. Ordering is in the defect table. |
| O5, shared buffer | "$S" --no-filename -pc x {0..499} on 500 operands cycling between x, LF and x CRLF produced the expected 500 bare counts. src/lib.rs:143 and src/text.rs:83 show the buffer lives across operands. |
| O6 | "$S" --help=1 and "$S" --version=1 both return 2. |
| O7 | No text CLI option exposes the plain-value matcher. Ran cargo test --lib matcher::tests::value_mode_treats_lf_as_data, one pass. src/matcher.rs:98 compiles the original HIR for values. |
| Stdin cursor and labels | printf 'x\ny\nx\n' piped to "$S" --until=x - - produced two labeled inputs, the first containing x and the second y then x. "$S" -c x - a on the same input printed (standard input):2 and a:1. |
| Headers, counts, Unix bytes | "$S" --no-filename x a b emitted x LF x CR LF. With headers an empty separator line preceded b's header. Adding -c to the headerless command emitted two bare counts of 1. A missing operand named byte FF appeared verbatim in stderr. APFS rejected creation of that name with EILSEQ. Successful non-UTF-8 count/header labels were checked by tracing the shared byte label. |
| Tab stops and levels | printf '\tx\n    q\n' piped to "$S" -n x emitted only the numbered first line. Width 0, 256 and 18446744073709551615 all return 2. The matrix below covers 1 and 255, -pp, -p3 and --parent=255. Exact tab arithmetic in lines.rs still loses information during block-record conversion. |
| Other stage rulings | On x LF y LF x LF, -v -p -t --include=x selected both x lines. Repeated --begin=y --begin=x --until=y --until=x selected all three lines. --exclude=x -e x returned 1. An invalid UTF-8 argument to --include returned 2. Inverted counts after include/exclude are checked in the oracle. |
| Line buffering | The release CLI suite's live-pipe line test passed. The count-line exception is reproducible above. |

## Optimization and validation coverage

I ran 480 independent release invocations, comparing bytes and status on a regular file and on stdin delivered by randomly sized writes. Tiny inputs used 1–17 byte writes with intermittent pauses. The OS may coalesce them. The 260-level fixture distinguishes --parent=255 from -t. Cases include a block ending exactly at 256 KiB, a 270,000-byte line in a crossing block, whitespace around block boundaries, adjacent selected blocks, mixed CRLF and an unterminated last-line hit. The oracle computes ancestor and section spans by backward/forward scans. All 480 matched. Its literal X pattern isolates the section algorithms; the previous findings and pipe tests exercise the additional matcher and CLI paths.

B1 discards only through a proven column-zero start while no selection is pending. B2 retains per-line marking for -n and skips a nested test when the target is already covered. B3's end-of-block pass shares the lossy width with its stack. B4 preserves stdin read-ahead separately from file read-ahead. B5's 21-byte prefix fits a decimal u64 and one mark. I found no reachable new panic in the reviewed binary paths. The file/pipe pairs agreed throughout the model.

Cargo test --release --test model --test cli --lib passed (36 library, 23 CLI, 2 model tests). Cargo test --test conformance passed. No source changes, full-scale performance run or Windows validation. Absolute gates remain unverified.

## Spec gaps

Sections 3 and 4 define the range for a parent level. They could state explicitly whether mixed spellings such as --parent=2 -p3 add and when an out-of-range sum is rejected with -t. The implementation adds them and checks the sum before top precedence. Section 4.7 could explicitly allow space for the longest unfinished line, which can exceed the nominal read buffer in default mode. Neither gap explains the loss of indentation order.

## Independent oracle

Run from the repository root with Python 3.

~~~python
import os, random, re, subprocess as sp, tempfile, time
from itertools import product
from pathlib import Path
R = random.Random(97651)
exe = 'target/release/sect'
def reference(data, level, invert, count, number, tab, filters):
    raw = re.findall(rb'[^\n]*\n|[^\n]+$', data)
    body = [re.sub(rb'\r?\n\Z', b'', line) for line in raw]
    col = [len(re.match(rb'[ \t]*', s)[0].expandtabs(tab))
           if s.strip(b' \t') else None for s in body]
    hits = {i for i,s in enumerate(body) if col[i] is not None and b'X' in s}
    covered, selected = set(), set()
    for i in hits:
        for _ in range(level):
            prev = next((j for j in range(i-1,-1,-1)
                         if col[j] is not None and col[j]<col[i]), None)
            if prev is None: break
            i = prev
        selected.add(i)
    sections = 0
    for i in sorted(selected):
        if i in covered: continue
        sections += 1
        end = next((j for j in range(i+1,len(col))
                    if col[j] is not None and col[j]<=col[i]), len(col))
        while col[end-1] is None: end -= 1
        covered.update(range(i,end))
    ids = [i for i in range(len(raw)) if ((i in covered) != invert)
           and (not filters or (b'q' in body[i] and b'y' not in body[i]))]
    if count:
        n = len(ids) if invert else sections
        return str(n).encode()+b'\n', int(n==0)
    return b''.join((str(i+1).encode()+(b':' if i in hits else b'-')
                     if number else b'')+raw[i] for i in ids), int(not ids)

def run(data,args,file):
    if file:
        path.write_bytes(data)
        p=sp.run([exe,*args,path],stdout=sp.PIPE,stderr=sp.PIPE)
        return p.stdout,p.returncode
    with tempfile.TemporaryFile() as out:
        p=sp.Popen([exe,*args],stdin=sp.PIPE,stdout=out,bufsize=0)
        at=0
        while at<len(data):
            size=R.randint(1,17 if len(data)<5000 else 2048)
            at+=os.write(p.stdin.fileno(),data[at:at+size])
            if len(data)<5000 and R.randrange(8)==0: time.sleep(.0001)
        p.stdin.close(); rc=p.wait(); out.seek(0)
        return out.read(),rc

base=b'\r\n\t \r\nroot\n X\r\n\nnext\n X\n  q\n   X\n    X\n\r\nshallowX\nlast\n X'
with tempfile.TemporaryDirectory() as d:
    path=Path(d)/'input'
    cases=0
    for mode,(v,c,n),kind in product(['','-p','-pp','-p3','--parent=255','-t'],product(range(2),repeat=3),range(5)):
        tab=R.choice([1,4,8,255]); filters=bool(R.randrange(2))
        data=[base,b'Z'*(262144-2)+b'\r\n'+base,b'root\r\n '+b'q'*270000+b'\n'+base,b''.join(b' '*i+b'q\n' for i in range(260))+b' '*260+b'X',
              b''.join(R.choice([b' ',b'\t',b'   ',b''])*R.randrange(6)+R.choice([b'qX',b'q',b'X',b'',b'yy',b'\r'])+R.choice([b'\r\n',b'\n']) for _ in range(90))+b'X'][kind]
        args=([mode] if mode else [])+(['-v'] if v else [])+(['-c'] if c else [])+(['-n'] if n else [])+(['--include=q','--exclude=y'] if filters else [])+[f'--tab-width={tab}','-e','X']
        want=reference(data,{'':0,'-p':1,'-pp':2,'-p3':3,'--parent=255':255,'-t':10000}[mode],v,c,n,tab,filters)
        for file in [True,False]:
            assert run(data,args,file)==want,(mode,v,c,n,kind,file)
            cases+=1
    print(cases,'passed')
~~~
