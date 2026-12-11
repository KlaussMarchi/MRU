import pandas as pd
import numpy as np
from scipy.interpolate import make_smoothing_spline
from scipy.signal import butter, filtfilt
import json, os, sys, shutil, datetime

JOURNAL   = sys.argv[1]    # PASTA DA GRAVAÇÃO, COM OS *.journal.csv DO APP
OUTPUT    = sys.argv[2]    # PASTA DA SESSÃO
META      = json.loads(open(sys.argv[3], 'r', encoding='utf-8').read())
TOLERANCE = 0.2            # s ENTRE A AMOSTRA DO MRU E A DA MESA NO CASAMENTO
STEADY    = 0.1            # graus DE EXCURSÃO DA MESA EM 1 s: ABAIXO DISSO A LINHA É static
POINTS    = 5              # A SPLINE SUAVIZADA PEDE CINCO PONTOS
CUTOFF    = 2.0            # Hz DO PASSA-BAIXA IDA E VOLTA DA REFERÊNCIA EM DEBUG: ACIMA DA ONDA E DA MESA, ABAIXO DO RUÍDO
FORMAT    = ['time', 'pitch', 'roll', 'yaw']
GAP       = 0.5            # s SEM PACOTE: OUTRO TRECHO DO RELÓGIO
CHUNK     = 200_000        # LINHAS POR BLOCO NA GRAVAÇÃO DE DADOS: O PICO DE MEMÓRIA NÃO CRESCE COM A DURAÇÃO
DIGITS    = 6              # CASAS DO time NOS CSV: O host DO DIÁRIO É EM µs
WINDOW    = 10.0           # s DO RELÓGIO DO APARELHO POR PONTO DA RETA DE DERIVA
SLACK     = 0.002          # s ACIMA DA RETA: A JANELA EM QUE O PC ATRASOU A LEITURA INTEIRA SAI DO AJUSTE


def send(event, **data):
    print(json.dumps({'event': event, **data}, ensure_ascii=False), flush=True)


# O DIÁRIO COMO VAI PARA O CSV: time EM µs E SEM A COLUNA layout QUANDO ELA NÃO MUDA
def tidy(frame):
    frame = frame.assign(time=frame.time.round(DIGITS))
    return frame.drop(columns='layout') if frame.layout.nunique() == 1 else frame


# O RELÓGIO DO APARELHO LEVADO AO DO PC, POR TRECHO (O time VOLTANDO É UM REINÍCIO): O MENOR ATRASO DE CHEGADA EM CADA JANELA E UMA RETA
# POR ELES, QUE SEGUE A DERIVA DO CRISTAL DE CADA PLACA (30 ppm SÃO 10 ms EM 5 min); COM MENOS DE TRÊS JANELAS, UM DESLOCAMENTO SÓ
def synchronize(host, time):
    delay   = host - time
    segment = (time.diff() < 0).cumsum()
    offset  = pd.Series(np.nan, index=time.index)

    for rows in time.groupby(segment).groups.values():
        window = time[rows] // WINDOW
        floor  = delay[rows].groupby(window).quantile(0.01)
        center = time[rows].groupby(window).median()
        fit    = [0.0, delay[rows].quantile(0.01)]

        if len(floor) >= 3:
            fit  = np.polyfit(center, floor, 1)
            keep = floor - np.polyval(fit, center) < SLACK
            fit  = np.polyfit(center[keep], floor[keep], min(1, keep.sum() - 1))    # UMA JANELA LIMPA SÓ DÁ O DESLOCAMENTO

        offset[rows] = np.polyval(fit, time[rows])

    return (time + offset).fillna(host)


# O DIÁRIO NO RELÓGIO DO PC
def load(path):
    frame = pd.read_csv(path).dropna(axis=1, how='all')

    if frame.empty:
        return frame

    if 'time' not in frame:
        return frame.rename(columns={'host': 'time'})

    frame['time'] = synchronize(frame.host, frame.time)
    return frame.drop(columns='host')


# O MESMO load() + tidy() SEM O DIÁRIO INTEIRO NA MEMÓRIA (24 h A 200 Hz PEDIRIAM ~8 GB): A 1ª PASSADA GUARDA SÓ host E time E VÊ
# AS COLUNAS VAZIAS, OS layout E AS COLUNAS QUE O pandas LERIA COMO float (UM NaN NUM BLOCO SÓ VIRARIA "352" NUNS E "352.0" NOUTROS); A 2ª GRAVA BLOCO A BLOCO
def stream(path, output):
    host, time, filled, floats, layouts = [], [], {}, set(), set()

    for chunk in pd.read_csv(path, chunksize=CHUNK):
        host.append(chunk.host.to_numpy(dtype=float))
        time.append(chunk.time.to_numpy(dtype=float))
        layouts |= set(chunk.layout.dropna())

        for column in chunk:
            filled[column] = filled.get(column, False) or bool(chunk[column].notna().any())
            floats |= {column} if chunk[column].dtype.kind == 'f' else set()

    if not host or not sum(map(len, host)):
        return 0, []

    host, time = pd.Series(np.concatenate(host)), pd.Series(np.concatenate(time))

    fixed = synchronize(host, time) if filled['time'] else host

    fixed   = (fixed - fixed.min()).round(DIGITS).to_numpy()
    columns = [column for column in filled if filled[column] and not (column == 'layout' and len(layouts) == 1)]
    done    = 0

    for index, chunk in enumerate(pd.read_csv(path, chunksize=CHUNK, usecols=columns, dtype={column: float for column in floats & set(columns)})):
        chunk = chunk.drop(columns='host') if 'time' in chunk else chunk.rename(columns={'host': 'time'})
        chunk['time'] = fixed[done:done + len(chunk)]
        chunk.to_csv(output, index=False, header=index == 0, mode='w' if index == 0 else 'a')
        done += len(chunk)

    return done, list(chunk.columns)


# O INSTANTE DE CADA PACOTE DO KERNEL: O CARIMBO TEM O JITTER DA LEITURA E O RELÓGIO DERIVA; A CONTAGEM DE PASSOS (PERDIDO CONTA DOIS) EM RETA, POR TRECHO, DÁ A GRADE DELE
def regularize(time):
    step    = np.median(np.diff(time))
    count   = np.r_[0, np.cumsum(np.maximum(np.round(np.diff(time) / step), 1))]
    segment = np.r_[0, np.cumsum(np.diff(time) > GAP)]
    fitted  = np.empty(len(time))

    for part in np.unique(segment):
        rows         = segment == part
        fitted[rows] = np.polyval(np.polyfit(count[rows], time[rows], 1), count[rows]) if rows.sum() > 1 else time[rows]

    return fitted


# REFERÊNCIA EM DEBUG: SEM A MESA, OS ÂNGULOS DO PRÓPRIO MRU FILTRADOS SEM ATRASO FAZEM O PAPEL DELA, NOS MESMOS INSTANTES
def getDebug(target):
    target = target[target.layout == 'scale'].sort_values('time')

    if len(target) <= 3 * POINTS:
        return pd.DataFrame(columns=FORMAT)

    b, a   = butter(2, CUTOFF, fs=1 / target.time.diff().median())
    angles = np.unwrap(np.radians(target[FORMAT[1:]].to_numpy()), axis=0)    # ROLL PERTO DE 180° E PROA PASSANDO POR 360° NÃO VIRAM DEGRAU
    return pd.DataFrame(np.c_[target.time, np.degrees(filtfilt(b, a, angles, axis=0))], columns=FORMAT)


# FORMATO DO Calibration: UMA LINHA POR AMOSTRA DO MRU NA ESCALA, COM A MESA SUAVIZADA NO INSTANTE DELA
def merge(target, reference, debug=False):
    target = target[target.layout == 'scale'].drop(columns='layout').dropna(axis=1, how='all')

    if target.empty or len(reference) < POINTS:
        return None

    names     = FORMAT[1:] if debug else ['pitch', 'roll']
    target    = target.sort_values('time').drop_duplicates('time')
    target    = target.assign(time=regularize(target.time.to_numpy()))    # A REFERÊNCIA NO INSTANTE DA AMOSTRA, NÃO NO DA LEITURA: SEM ISSO O Format DERIVA O JITTER
    target    = target.add_prefix('target_').rename(columns={'target_time': 'time'})
    reference = reference[['time'] + names].add_prefix('ref_').rename(columns={'ref_time': 'time'}).sort_values('time').drop_duplicates('time')
    angles    = [f'ref_{name}' for name in names]

    data = pd.merge_asof(target, reference, on='time', direction='nearest', tolerance=TOLERANCE)
    near = data[angles].notna()

    if not debug:
        data[angles] = np.c_[[make_smoothing_spline(reference.time, reference[angle])(data.time) for angle in angles]].T    # O Format E O 4 - Heave DERIVAM DUAS VEZES: OS DEGRAUS DE 0,018° DO ENCODER VIRARIAM PICO
        data['ref_yaw'] = 0.0    # A MESA SÓ TEM OS EIXOS DE ROLAGEM E ARFAGEM

    data[angles] = data[angles].where(near).bfill().ffill()    # ANTES DO PRIMEIRO PACOTE A MESA ESTÁ PARADA NA POSIÇÃO INICIAL

    window = max(int(round(1.0 / data.time.diff().median())), 1)
    swing  = data[angles].rolling(window, min_periods=1, center=True)    # PARADO ANTES E DEPOIS: A PARTIDA DA MESA TEM O PICO DO BRAÇO
    data['static'] = (swing.max() - swing.min()).max(axis=1) < STEADY

    columns = [column for column in data.columns if column.startswith(('target_', 'ref_'))]
    return data[['time', 'static'] + columns]


names      = [name for name in ['target', 'reference'] if os.path.exists(f'{JOURNAL}/{name}.journal.csv')]
frames     = {}
saved      = {}
monitoring = META.get('reference') is None and names == ['target']    # O APP SÓ PEDE REFERÊNCIA NUM ENSAIO DE CALIBRAÇÃO; FORA DELE GRAVA SÓ O MRU
os.makedirs(OUTPUT, exist_ok=True)

if monitoring:
    send('progress', step=1, steps=2, stage='Gravando mru.csv', message='target.journal.csv em blocos')
    rows, header = stream(f'{JOURNAL}/target.journal.csv', f'{OUTPUT}/mru.csv')
    saved        = {'target': rows} if rows else {}
else:
    for step, name in enumerate(names, 1):
        send('progress', step=step, steps=len(names) + 2, stage='Lendo os diários', message=f'lendo {name}.journal.csv')
        frames[name] = load(f'{JOURNAL}/{name}.journal.csv')

    start = min([frame.time.min() for frame in frames.values() if not frame.empty] or [0])

    for name, frame in frames.items():
        if frame.empty:
            continue

        frame['time'] -= start
        tidy(frame).to_csv(f'{OUTPUT}/{name}.csv', index=False)
        saved[name] = len(frame)

    send('progress', step=len(names) + 1, steps=len(names) + 2, stage='Casando MRU e plataforma', message=f'{saved} amostras salvas')

debug       = META.get('reference') == 'debug' and 'target' in saved and 'reference' not in saved
complete    = all(name in saved for name in ['target', 'reference'])
data        = merge(frames['target'], getDebug(frames['target']), debug=True) if debug else merge(frames['target'], frames['reference']) if complete else None
warnings    = META.pop('warnings', [])
calibrating = META.get('reference') is not None or complete
META['reference'] = 'debug' if debug else 'table' if complete else None

if calibrating and data is None:
    warnings.append('o MRU não estava na escala (SCALE) ou a referência tem poucos pontos: sem data.csv de calibração')

if debug and data is not None:
    warnings.append('referência em debug: os ângulos do próprio MRU filtrados fazem o papel da plataforma; a calibração e o relatório saem marcados e não valem como certificado')

info = {
    'description': 'mru.csv = o que o MRU transmitiu, nas colunas do stream, com time em s desde o início' if monitoring else 'target = MRU em teste, reference = plataforma de referência (Reference, encoders)',
    'created': datetime.datetime.now().isoformat(timespec='seconds'),
    'samples': saved,
    'calibration': data is not None,
    'warnings': warnings,
    **META
}

if monitoring:
    info |= {'columns': header}

if data is not None:
    send('progress', step=len(names) + 2, steps=len(names) + 2, stage='Gravando data.csv', message=f'{len(data)} linhas para o Calibration')
    data.to_csv(f'{OUTPUT}/data.csv', index=False)
    info |= {'data': len(data), 'static': int(data.static.sum()), 'rate': round(1 / data.time.diff().median(), 2), 'duration': round(float(data.time.iloc[-1] - data.time.iloc[0]), 1)}

with open(f'{OUTPUT}/info.json', 'w', encoding='utf-8') as file:
    file.write(json.dumps(info, indent=4, ensure_ascii=False))

if os.path.realpath(JOURNAL) != os.path.realpath(OUTPUT):
    shutil.rmtree(JOURNAL, ignore_errors=True)

send('result', data={'folder': OUTPUT, **info}, message=f'sessão salva em {OUTPUT}')
