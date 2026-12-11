import os, sys, time, select, tty, json, subprocess, shutil
import numpy as np
from scipy.optimize import curve_fit

WORK    = sys.argv[1]
STATE   = f'{WORK}/state'
HOST    = f'{WORK}/ref-host'
HOMING  = 25     # s ATÉ O $HOMED!, COM A MESA PARTINDO DE QUALQUER PONTO DO CURSO
STILL   = 20     # s PARADA DEPOIS DO $motion_start!
COUNT   = 0.018  # graus POR BORDA DO ENCODER
results = []


def check(name, ok, detail=''):
    results.append(bool(ok))
    print('PASS' if ok else 'FAIL', name, str(detail)[:230], flush=True)


def control(name, value):
    with open(f'{STATE}/{name}', 'w') as file:
        file.write(value)


def launch():
    env = {key: value for key, value in os.environ.items() if not key.endswith('_FD')}
    env['REF_STATE'] = STATE
    subprocess.Popen([HOST], env=env, stdout=open(f'{WORK}/run.log', 'w'), stderr=subprocess.STDOUT)


# UMA PLACA NOVA EM FOLHA: NVS VAZIA E A MESA PARADA FORA DO NÍVEL, ONDE O BOOT ANTERIOR A DEIXOU
def boot():
    subprocess.run(['pkill', '-x', 'ref-host'])
    time.sleep(0.2)
    shutil.rmtree(STATE, ignore_errors=True)
    os.makedirs(STATE)
    launch()
    time.sleep(0.3)
    return Port(open(f'{STATE}/usb').read().strip())


# A PONTA DO COMPUTADOR NO PTY: COMANDOS, RESPOSTAS E AS LINHAS DO STREAM
class Port:
    def __init__(self, path):
        self.fd     = os.open(path, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
        self.buffer = b''
        tty.setraw(self.fd)

    def send(self, text):
        os.write(self.fd, (text + '\r\n').encode())

    def read(self, seconds, until=None):
        end    = time.time() + seconds
        output = []

        while time.time() < end:
            if select.select([self.fd], [], [], 0.01)[0]:
                try:
                    self.buffer += os.read(self.fd, 65536)
                except OSError:
                    time.sleep(0.05)

            while b'\n' in self.buffer:
                line, self.buffer = self.buffer.split(b'\n', 1)
                output.append((time.time(), line.decode('utf8', 'replace').strip()))

                if until and until in output[-1][1]:
                    return [text for _, text in output]

        return [text for _, text in output]

    def stamped(self, seconds):
        self.read(0)
        end    = time.time() + seconds
        output = []

        while time.time() < end:
            if select.select([self.fd], [], [], 0.01)[0]:
                self.buffer += os.read(self.fd, 65536)

            while b'\n' in self.buffer:
                line, self.buffer = self.buffer.split(b'\n', 1)
                output.append((time.time(), line.decode('utf8', 'replace').strip()))

        return output

    def ask(self, command, until, seconds=2):
        self.read(0.02)
        self.send(command)
        return next((line for line in self.read(seconds, until) if until in line), None)

    def status(self):
        answer = self.ask('$status!', '"device"')
        return json.loads(answer) if answer else None

    def wait(self, text, seconds):
        return text in self.read(seconds, text)


def getRows(lines):
    rows = []

    for line in lines:
        if line.startswith('[') and line.endswith(']'):
            rows.append([float(value) for value in line[1:-1].split(',')])

        if line.startswith('{"time"'):
            sample = json.loads(line)
            rows.append([sample['time'], sample['pitch'], sample['roll']])

    return np.array(rows).reshape(-1, 3)


def testBoot(port):
    lines = port.read(HOMING, '$HOMED!')
    check('boot se apresenta na porta', any('Device Started' in line for line in lines) and any('Encoders' in line for line in lines), lines[:6])
    check('homing termina com $HOMED!', '$HOMED!' in lines, lines[-3:])

    status = port.status()
    check('no nível depois do homing', status and status['stage'] == 'idle' and status['homed'] and max(map(abs, status['angles'] + status['motor'])) < COUNT, status)
    check('fins de curso soltos no nível', status and status['switches'] == [0, 0, 0, 0], status and status['switches'])


def testIdentity(port):
    check('$ackoneledge! responde $MICACK!', port.ask('$ackoneledge!', '$MICACK!'))
    check('$firmware! dá a versão', port.ask('$firmware!', 'v1.'))
    check('$check_sensor! OK no nível', port.ask('$check_sensor!', 'OK') == 'OK')
    check('ID:frequency$ lê a configuração', port.ask('ID:frequency$', '$200!'))

    settings = json.loads(port.ask('$settings!', '"protocol"') or '{}')
    check('padrões de fábrica: LIST, 200 Hz, sem autostream', settings == {'protocol': 1, 'frequency': 200, 'autostream': False}, settings)

    status = port.status()
    check('$status! diz que é a mesa, a 460800', status and status['device'] == 'reference' and status['baud'] == 460800, status)
    check('$status! sem pitch na raiz (o app leria como amostra)', status and 'pitch' not in status and 'roll' not in status)


def testList(port):
    port.send('$stream_start!')
    lines = [text for _, text in port.stamped(3.0)]
    rows  = getRows(lines)
    step  = np.diff(rows[:, 0])
    check('LIST [time,pitch,roll] a 200 Hz', len(rows) > 560 and abs(1 / np.median(step) - 200) < 1, (len(rows), 1 / np.median(step)))
    check('time começa no $stream_start! e anda sem buraco', rows[0, 0] < 0.02 and step.min() > 0 and step.max() < 0.0076, (rows[0, 0], step.min(), step.max()))
    check('nenhuma linha estranha no stream', all(line.startswith('[') for line in lines), [line for line in lines if not line.startswith('[')][:3])

    answer = port.ask('$status!', '"device"')
    check('resposta inteira no meio do stream', answer and json.loads(answer)['streaming'], answer)

    port.send('$stream_stop!')
    port.read(0.3)
    check('$stream_stop! cala a porta', not getRows(port.read(1.0)).size)


def fitSine(rows):
    model     = lambda t, a, f, phase: a * np.sin(2 * np.pi * f * t + phase)
    params, _ = curve_fit(model, rows[:, 0], rows[:, 1], p0=[15, 0.3, 0])
    return abs(params[0]), params[1], np.std(rows[:, 1] - model(rows[:, 0], *params))


def testMotion(port):
    port.send('$stream_start!')
    check('$motion_start! aceito', port.ask('$motion_start!', '$OK:motion_start!'))

    status = port.status()
    check('etapa still logo depois do start', status and status['stage'] == 'still', status and status['stage'])
    check('$encoder_reset! recusado com o programa rodando', port.ask('$encoder_reset!', '$ERROR:running!'))

    lines = [text for _, text in port.stamped(STILL + 12)]
    rows  = getRows(lines)
    still = rows[(rows[:, 0] > 1) & (rows[:, 0] < STILL - 0.5)]
    swing = rows[rows[:, 0] > STILL + 3]
    check('parada no nível nos 20 s', np.abs(still[:, 1:]).max() < COUNT, np.abs(still[:, 1:]).max())

    amplitude, frequency, residue = fitSine(swing)
    check('pitch em senoide de 15° a 0,3 Hz', abs(amplitude - 15) < 0.6 and abs(frequency - 0.3) < 0.002, (amplitude, frequency))
    check('o encoder mede a mesa, não o alvo: resíduo do motor só de alguns décimos', residue < 1.5, residue)
    check('roll parado durante o pitch', np.abs(swing[:, 2]).max() < COUNT, np.abs(swing[:, 2]).max())

    status = port.status()
    gap    = np.abs(np.array(status['angles']) - np.array(status['motor'])).max()
    check('encoder bate com o passo do motor', status['stage'] == 'pitch' and gap < 0.03, (status['stage'], gap))

    check('$motion_stop! aceito', port.ask('$motion_stop!', '$OK:motion_stop!'))
    port.read(3)
    status = port.status()
    check('volta ao nível e espera', status['stage'] == 'idle' and max(map(abs, status['angles'])) < COUNT, status)
    port.send('$stream_stop!')


def testZero(port):
    check('$encoder_reset! no nível', port.ask('$encoder_reset!', '$OK:encoder_reset!'))
    status = port.status()
    check('encoders e motores zerados', status['angles'] == [0, 0] and status['motor'] == [0, 0], status)


def testJson(port):
    check('CS: só grava', port.ask('CS:protocol$0!', '$OK:protocol=0!') and port.ask('CS:frequency$50!', '$OK:frequency=50!'))
    port.send('MICRS')
    check('MICRS reinicia e refaz o homing', port.wait('$HOMED!', HOMING))

    port.send('$stream_start!')
    lines = [text for _, text in port.stamped(2.0)]
    rows  = getRows(lines)
    check('JSON {"time","pitch","roll"} a 50 Hz', lines and all(line.startswith('{"time"') for line in lines) and abs(1 / np.median(np.diff(rows[:, 0])) - 50) < 0.5, lines[:2])
    port.send('$stream_stop!')


def testAutostream(port):
    check('CF: grava e reinicia', port.ask('CF:autostream$1!', 'autostream set to 1'))
    lines = port.read(4.0)
    check('autostream transmite sem comando', getRows(lines).size > 0, lines[-2:])

    check('$ERASE! volta ao padrão', port.ask('$ERASE!', '$ERASED!'))
    port.wait('$HOMED!', HOMING)
    settings = json.loads(port.ask('$settings!', '"protocol"') or '{}')
    check('padrões depois do $ERASE!', settings == {'protocol': 1, 'frequency': 200, 'autostream': False}, settings)


def testFault(port):
    control('switch', 'pitch_max')
    check('fim de curso fora do homing vira $FAULT', port.wait('$FAULT:pitch!', 2))
    check('falha recusa o $motion_start!', port.ask('$motion_start!', '$ERROR:fault!'))
    check('falha: $check_sensor! NOT WORKING', port.ask('$check_sensor!', 'NOT WORKING'))

    control('switch', '')
    check('$home! limpa a falha', port.ask('$home!', '$OK:home!') and port.wait('$HOMED!', HOMING))
    check('homing de novo recusa o start até terminar', port.status()['stage'] == 'idle')


# UMA FALHA DO EIXO DURANTE O PITCH: O QUE O $check_sensor! E O $status! DIZEM DEPOIS DE ALGUNS SEGUNDOS BALANÇANDO
def runFault(port, name, value, seconds=STILL + 6):
    control(name, value)
    port.ask('$motion_start!', '$OK:motion_start!')
    port.read(seconds)
    status = port.status()
    sensor = port.ask('$check_sensor!', 'O')
    port.ask('$motion_stop!', '$OK')
    control(name, '')
    port.read(3)
    return status, sensor


def testFaults(port):
    status, sensor = runFault(port, 'encoder', 'dead_pitch')
    check('encoder solto: o motor anda e o encoder não', sensor == 'NOT WORKING' and not status['working'], (sensor, status['angles'], status['motor']))
    port.ask('$home!', '$OK')
    port.wait('$HOMED!', HOMING)

    status, sensor = runFault(port, 'slip', 'pitch')
    check('motor perdendo passo: encoder diverge do passo', sensor == 'NOT WORKING', (status['angles'], status['motor']))
    port.ask('$home!', '$OK')
    port.wait('$HOMED!', HOMING)

    status, sensor = runFault(port, 'encoder', 'bounce')
    check('repique nas bordas não desloca a contagem', sensor == 'OK' and status['errors'] == [0, 0], (status['angles'], status['motor'], status['errors']))

    status, sensor = runFault(port, 'encoder', 'skip')
    check('borda perdida aparece em errors', status['errors'][0] > 0, status['errors'])
    check('a contagem fica a no máximo 2 bordas por erro do motor', abs(status['angles'][0] - status['motor'][0]) <= 2 * COUNT * status['errors'][0] + COUNT, (status['angles'], status['motor'], status['errors']))


port = boot()
testBoot(port)
testIdentity(port)
testList(port)
testMotion(port)
testZero(port)
testJson(port)
testAutostream(port)
testFault(port)
testFaults(port)
subprocess.run(['pkill', '-x', 'ref-host'])
print(f'TOTAL {len(results)} casos, {results.count(False)} FALHAS')
