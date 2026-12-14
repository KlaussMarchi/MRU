import { useEffect, useRef, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { open } from '@tauri-apps/plugin-dialog'
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome'
import { faBullseye, faCheck, faCircle, faFileCsv, faStop } from '@fortawesome/free-solid-svg-icons'
import Page from '../../components/Page'
import { ConnectControls } from '../../components/ConnectionBar'
import LiveChart from '../../components/LiveChart'
import QuantityPicker from '../../components/QuantityPicker'
import AsyncButton from '../../components/AsyncButton'
import Dropdown from '../../components/Dropdown'
import { useConfirm } from '../../components/Dialog'
import { useDevice, useLive } from '../../contexts/DeviceContext'
import { useGlobalContext } from '../../contexts/GlobalContext'
import { call, getBaud, getStamp, getStored, setStored, formatBytes, formatDuration, getQuantity, getColor, LAYOUTS, FREQUENCIES, STILL, VARIABLES } from '../../utils'
import './styles.css'

const STAGE   = 100    // s DE CADA ETAPA DO PROGRAMA DA PLATAFORMA DEPOIS DOS STILL s PARADA
const PHASES  = ['Parada', 'Pitch', 'Roll', 'Repouso'].map((label, index) => ({label, start: index ? STILL + (index - 1) * STAGE : 0, end: STILL + index * STAGE}))
const MINIMUM = PHASES[PHASES.length - 1].end

const KINDS = [
    {key: 'calibration', icon: faBullseye, label: 'Ensaio de calibração', hint: `MRU e plataforma · ${formatDuration(MINIMUM)}`},
    {key: 'data', icon: faFileCsv, label: 'Registro de dados', hint: 'só o MRU, sem limite'}
]

const MODES = [
    {key: 'calibrated', label: 'Calibrado', streamer: 0, layout: 'calibrated', detail: 'Saída de operação, com a calibração do MRU.'},
    {key: 'scale', label: 'Escala', streamer: 2, layout: 'scale', detail: 'Unidades físicas, sem calibração.'},
    {key: 'raw', label: 'Bruto', streamer: 1, layout: 'raw', detail: 'Inteiros do Kernel, sem conversão.'},
    {key: 'calibration', label: 'Modo calibração', layout: 'scale', detail: 'SCALE · LIST · 200 Hz a 460800 bps.'}
]

const PROTOCOLS = [{value: 1, label: 'LIST'}, {value: 0, label: 'JSON'}]
const WINDOWS   = [{value: 30, label: '30 s'}, {value: 60, label: '1 min'}, {value: 300, label: '5 min'}]
const NAMES     = {table: 'plataforma', debug: 'debug (o próprio MRU)'}
const IDLE      = ['off', 'error', 'waiting']
const WORKING   = ['searching', 'syncing', 'rebooting']
const SUBTITLES = {recording: 'Pode trocar de tela: a gravação continua em segundo plano', pending: 'Gravação encerrada: confira os números e salve a sessão', saving: 'Salvando a sessão', saved: 'Sessão salva'}


// O FIM DA GRAVAÇÃO DIZ SE O ENSAIO SERVE: PAROU NOS s PARADOS OU ANTES DE FECHAR O CICLO DA PLATAFORMA
function getEnding(info){
    return info.released == null || info.elapsed == null || info.elapsed >= MINIMUM ? [] :
           info.elapsed < info.released ? [`a gravação terminou nos ${STILL} s parados: a plataforma não chegou a se mover`] :
                                          [`a gravação parou em ${formatDuration(info.elapsed)}, antes do fim do ciclo de ${formatDuration(MINIMUM)}`]
}

// UMA GRAVAÇÃO NÃO SALVA VOLTA COMO PENDENTE: O recording.json DIZ COMO PAROU; SEM ELE O APP OU O PC CAIU E O DIÁRIO VAI ATÉ O ÚLTIMO SEGUNDO GRAVADO
function getRecovered(item){
    const meta    = item.meta ?? {mode: 'desconhecido', reference: null}
    const started = item.recording?.started ?? (meta.started ? Date.parse(meta.started) / 1000 : null)
    const info    = item.recording ?? {folder: item.path, started, elapsed: item.modified && started ? item.modified - started : null, rows: {}, released: meta.released ?? null}
    const how     = !item.recording ? ['a gravação foi interrompida (o app fechou ou o PC desligou): os dados vão até o último segundo gravado'] : item.recording.limit && item.recording.elapsed >= item.recording.limit ? [`parou sozinha pela duração programada (${formatSpan(item.recording.limit)})`] : []
    const error   = item.recording?.error ? [item.recording.error] : []
    return {journal: item.path, info, meta: {...meta, duration: Math.round(info.elapsed ?? 0), warnings: [...new Set([...(meta.warnings ?? []), ...getEnding(info), ...how, ...error])]}}    // O meta.json DE UMA TENTATIVA DE SALVAR QUE FALHOU JÁ TRAZ OS AVISOS
}

// O QUE MANDAR AO MRU PARA ENTRAR NO MODO; NO CONVERSOR O BAUD ACOMPANHA A TAXA DO STREAM
function getChanges(mode, frequency, protocol, link){
    if(mode.key == 'calibration')
        return {kernel_mode: 0, device_mode: 1}

    const changes = {device_mode: 0, kernel_mode: 0, streamer_mode: mode.streamer, protocol, frequency, autostream: 1}
    return link.kind == 'converter' ? {...changes, baudrate: Math.max(getBaud(protocol, frequency), 115200)} : changes
}

function getPort(link){
    return `${link.simulated ? link.label ?? 'simulado' : link.label ?? link.port}${link.kind == 'converter' ? ` · ${link.baud} bps` : ''}`
}

// O MRU EM UMA FRASE, NA COR DO QUE AINDA FALTA PARA GRAVAR, E O DETALHE QUE EXPLICA
function getMruState(link, {stream, prepared, calibration, applying, progress, discovery}){
    return applying                                  ? {tone: 'warn', pill: 'mudando o modo', pulse: true, text: 'Mudando o modo do MRU', detail: progress} :
           WORKING.includes(link.state) || link.busy ? {tone: 'warn', pill: 'procurando', pulse: true, text: 'Procurando o MRU', detail: discovery || link.message} :
           link.state == 'off'                       ? {tone: '', pill: 'desconectado', text: 'Conecte o MRU', detail: 'ligue a fonte e o USB do conversor e clique em Conectar'} :
           IDLE.includes(link.state)                 ? {tone: '', pill: 'não encontrado', text: 'Nenhum MRU respondeu', detail: link.message || 'confira a fonte, o cabo e o USB do conversor'} :
           link.state == 'open'                      ? {tone: 'warn', pill: 'sem resposta', text: 'A porta abriu, mas o MRU não respondeu', detail: link.message} :
           !stream                                   ? {tone: 'warn', pill: 'parado', text: 'Conectado, mas sem transmitir', detail: getPort(link)} :
           calibration && !prepared                  ? {tone: 'warn', pill: 'fora do modo', text: `Transmitindo em ${stream}`, detail: 'o ensaio precisa do modo calibração: SCALE a 200 Hz'} :
                                                       {tone: 'ok', pill: 'pronto', text: calibration ? 'No modo calibração' : `Transmitindo em ${stream}`, detail: `${getPort(link)} · ${calibration ? stream : link.status?.id ?? 'MRU'}`}
}

function getTableState(link, rate, debug, discovery){
    const stage = link.status?.stage
    return WORKING.includes(link.state) || link.busy ? {key: 'searching', tone: 'warn', pill: 'procurando', pulse: true, text: 'Procurando a plataforma', detail: discovery || link.message} :
           IDLE.includes(link.state) && debug        ? {key: 'debug', tone: 'warn', pill: 'debug', text: 'Referência em debug, sem a plataforma', detail: 'os ângulos do próprio MRU, filtrados: a calibração sai sem validade'} :
           link.state == 'off'                       ? {key: 'off', tone: '', pill: 'desconectada', text: 'Conecte a plataforma', detail: 'ligue a fonte e o USB da placa: ela faz o homing sozinha'} :
           IDLE.includes(link.state)                 ? {key: 'off', tone: '', pill: 'não encontrada', text: 'Nenhuma plataforma respondeu', detail: link.message || 'confira a fonte e o USB da placa'} :
           link.state != 'synced' || !rate           ? {key: 'silent', tone: 'warn', pill: 'sem dados', text: 'A porta abriu, mas a plataforma não transmite', detail: link.message} :
           stage == 'fault'                          ? {key: 'fault', tone: 'bad', pill: 'em falha', text: 'Parada num fim de curso', detail: 'confira a mesa e refaça o homing'} :
           stage == 'homing'                         ? {key: 'homing', tone: 'warn', pill: 'homing', pulse: true, text: 'Fazendo o homing', detail: 'espere a plataforma parar no nível'} :
                                                       {key: 'ready', tone: 'ok', pill: 'pronta', text: 'No nível, esperando o ensaio', detail: `${link.label ?? link.port} · ${Math.round(rate)} Hz`}
}

function getName(pending){
    return getStamp(new Date((pending.info.started ?? Date.now() / 1000) * 1000))
}

function formatSpan(seconds){
    const minutes = Math.round(seconds / 60)
    const [h, m]  = [Math.floor(minutes / 60), minutes % 60]
    return [h && `${h} h`, (m || !h) && `${m} min`].filter(Boolean).join(' ')
}

function formatClock(seconds){
    const total = Math.max(0, Math.floor(seconds))
    const pad   = value => String(value).padStart(2, '0')
    const [h, m, s] = [Math.floor(total / 3600), Math.floor(total / 60) % 60, total % 60]
    return h ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`
}


// UM PASSO DA GRAVAÇÃO: O NÚMERO (✓ QUANDO PRONTO), O NOME, O ESTADO EM DESTAQUE NA COR DELE E A AÇÃO QUE FALTA; O PRIMEIRO PASSO SEM COR GANHA O CONTORNO DE "É AQUI"
function StepCard({step, name, state, next, link, children}){
    return (
        <section className={`StepCard ${state.tone} ${next ? 'next' : ''}`}>
            <div className='StepHead'>
                <span className='StepNumber'>{state.tone == 'ok' ? <FontAwesomeIcon icon={faCheck}/> : step}</span>
                <span className='StepName'>{name}</span>
                <span className={`Pill ${state.tone}`}><span className={`Dot ${state.pulse ? 'pulse' : ''}`}/>{state.pill}</span>
            </div>

            <div className='StepText'>{state.text}</div>
            <div className='StepDetail'><span className={state.alert ? 'alert' : ''} title={state.detail}>{state.detail}</span>{link}</div>
            {children}
        </section>
    )
}


export default function AcquisitionPage(){
    const navigate = useNavigate()
    const {links, discovery, configure, send, sync, disconnect} = useDevice()
    const {stats, recording} = useLive()
    const {settings, jobs, startJob, clearJob, setSelection, python} = useGlobalContext()
    const [format, setFormat]        = useState({mode: 'calibration', frequency: 100, protocol: 1})
    const [debug, setDebug]          = useState(false)
    const [applying, setApplying]    = useState(false)
    const [progress, setProgress]    = useState('')
    const [failure, setFailure]      = useState('')
    const [error, setError]          = useState('')
    const [pending, setPendingState] = useState(getStored('acquisition', null))
    const [name, setName]            = useState(pending ? getName(pending) : '')
    const [folder, setFolder]        = useState(null)
    const [view, setViewState]       = useState(getStored('acquisition-view', {chart: {quantity: 'attitude', keys: ['pitch', 'roll']}, seconds: 60}))
    const [limited, setLimited]      = useState(false)
    const [hours, setHours]          = useState('')
    const [minutes, setMinutes]      = useState('')
    const [orphans, setOrphans]      = useState([])
    const [baseline, setBaseline]    = useState(null)    // OS PERDIDOS QUANDO A GRAVAÇÃO COMEÇOU: O CONTADOR DO STREAM VEM DESDE A CONEXÃO
    const [confirmation, ask]        = useConfirm()
    const active                     = useRef(null)    // A PASTA QUE ESTA TELA VIU GRAVANDO: SE ELA PARAR SEM O CLIQUE, FOI A DURAÇÃO PROGRAMADA

    const kind        = view.kind ?? 'calibration'    // A VISTA GUARDADA ANTES DO TIPO NÃO O TEM
    const calibration = kind == 'calibration'
    const link        = links.mru
    const tableLink   = links.table
    const mru         = stats.mru
    const table       = stats.table
    const synced      = link.state == 'synced'
    const flowing     = (mru?.rate ?? 0) > 0
    const stream      = flowing ? `${LAYOUTS[mru.layout]?.label ?? '?'} · ${mru.format?.toUpperCase()} · ${Math.round(mru.rate)} Hz` : null
    const prepared    = flowing && mru.layout == 'scale' && mru.rate > 150    // O QUE O MODO AQUISIÇÃO ENTREGA E O PIPELINE DE CALIBRAÇÃO ESPERA
    const tableOn     = !IDLE.includes(tableLink.state)
    const mruState    = getMruState(link, {stream, prepared, calibration, applying, progress, discovery})
    const tableState  = getTableState(tableLink, table?.rate ?? 0, debug, discovery)
    const reference   = !calibration ? null : tableState.key == 'ready' ? 'table' : tableState.key == 'debug' ? 'debug' : null
    const mode        = MODES.find(item => item.key == format.mode)
    const inMode      = mode.key == 'calibration' ? prepared : flowing && mru.layout == mode.layout && Math.abs(mru.rate - format.frequency) <= Math.max(1, 0.05 * format.frequency) && (mru.format == 'json') == (format.protocol == 0)    // O QUE JÁ CHEGA É O MODO ESCOLHIDO: NADA A APLICAR
    const lost        = Math.max(0, (mru?.lost ?? 0) - (baseline?.lost ?? 0))
    const job         = jobs.session
    const quantity    = getQuantity(view.chart.quantity)
    const platform    = quantity.key == 'attitude' && table ? view.chart.keys.filter(key => key != 'yaw') : []
    const lines       = [...view.chart.keys.map(key => ({key, label: `${VARIABLES[key].label} MRU`, color: getColor(key)})), ...platform.map(key => ({key, role: 'table', label: `${VARIABLES[key].label} plataforma`, color: getColor(key), dash: [6, 4]}))]

    const [h, m]   = [hours, minutes].map(text => text.trim() == '' ? 0 : Number(text.trim()))    // TEXTO E NÃO type=number: O WebKit DEVOLVE VAZIO PARA O QUE NÃO ENTENDE
    const valid    = [h, m].every(value => Number.isInteger(value) && value >= 0) && h * 60 + m > 0
    const limit    = !calibration && limited && valid ? (h * 60 + m) * 60 : null
    const badLimit = !calibration && limited && !valid
    const wrong    = badLimit && Boolean(hours.trim() || minutes.trim())    // VAZIO AINDA NÃO É ERRO: SÓ O QUE FOI DIGITADO E NÃO SERVE FICA VERMELHO

    const durationState = badLimit ? {tone: 'warn', pill: 'falta o tempo', text: 'Digite horas e minutos inteiros', detail: 'por exemplo 48 h, ou 0 h e 30 min'} :
                          limit    ? {tone: 'ok', pill: 'com limite', text: `Para sozinha em ${formatSpan(limit)}`, detail: 'ou antes, se você clicar em Parar'} :
                                     {tone: 'ok', pill: 'sem limite', text: 'Grava até você clicar em Parar', detail: 'pode durar horas ou dias: trocar de tela não interrompe e o PC não dorme'}

    const steps = calibration ? [mruState, tableState] : [mruState, durationState]
    const next  = steps.findIndex(item => item.tone != 'ok')

    const reason = !flowing && IDLE.includes(link.state) ? 'Conecte o MRU no passo 1.' :
                   applying                              ? 'Esperando o MRU voltar no modo novo.' :
                   !flowing                              ? 'O MRU não está transmitindo: veja o passo 1.' :
                   calibration && !prepared              ? 'Ponha o MRU no modo calibração no passo 1.' :
                   calibration && !reference && tableOn  ? 'A plataforma ainda não está pronta: veja o passo 2.' :
                   calibration && !reference             ? 'Conecte a plataforma de referência no passo 2.' :
                   badLimit                              ? 'Digite por quanto tempo gravar no passo 2.' : ''

    async function refreshOrphans(){
        const list = await call('list_recordings', {folder: settings.sessions}).catch(() => [])
        setOrphans(list)
        return list
    }

    useEffect(() => {
        if(recording){
            active.current = recording.folder
            return
        }

        const folder = active.current    // AINDA MARCADA: PAROU SEM O CLIQUE, PELA DURAÇÃO PROGRAMADA
        active.current = null
        refreshOrphans().then(list => {
            const item = folder && list.find(entry => entry.path == folder)

            if(item && !getStored('acquisition', null))
                setPending(getRecovered(item))
        })
    }, [recording?.folder, settings.sessions])

    useEffect(() => {
        if(recording && baseline?.folder != recording.folder)    // A TELA VOLTOU NO MEIO DA GRAVAÇÃO: O meta.json DO INÍCIO GUARDA O CONTADOR
            call('read_text', {path: `${recording.folder}/meta.json`}).then(text => setBaseline({folder: recording.folder, lost: JSON.parse(text).devices.target?.lost ?? 0})).catch(() => null)
    }, [recording?.folder])

    useEffect(() => {
        if(tableOn)
            setDebug(false)    // A PLATAFORMA QUE CAIR DEPOIS NÃO VIRA REFERÊNCIA EM DEBUG SEM NINGUÉM VER
    }, [tableOn])

    // O TIPO E A REFERÊNCIA VÊM DA GRAVAÇÃO, NÃO DA TELA: SAIR DA PÁGINA NO MEIO NÃO OS MUDA; ended = false NO INÍCIO, QUANDO OS AVISOS DO FIM NÃO FAZEM SENTIDO
    function getMeta(info, ended = true){
        const source = info.still == null ? null : info.rows.reference != null ? 'table' : 'debug'
        return {
            mode: stream ?? '—',
            reference: source,
            started: new Date(info.started * 1000).toISOString(),
            duration: Math.round(info.elapsed),
            still: info.still,
            released: info.released,
            limit: info.limit,
            align: link.status?.align ?? null,
            mru: link.status,
            settings: link.settings,
            platform: source == 'table' ? tableLink.status ?? null : null,
            devices: {target: stats.mru ?? null, reference: source == 'table' ? stats.table ?? null : null},
            warnings: ended ? [...(lost > 0 ? [`${lost} pacotes do MRU perdidos pelo salto no time`] : []), ...getEnding(info)] : []
        }
    }

    function setView(changes){
        const next = {...view, ...changes}
        setViewState(next)
        setStored('acquisition-view', next)
    }

    function setPending(value){
        setPendingState(value)
        setStored('acquisition', value)

        if(value){
            setName(getName(value))
            setFolder(null)
        }
    }

    async function apply(target){
        setFailure('')
        setApplying(true)

        try {
            await configure(getChanges(target, format.frequency, format.protocol, link), setProgress)

            if(!flowing && target.key != 'calibration')
                await send('$stream_start!')
        }
        catch(failed) {
            setFailure(String(failed))
        }
        finally {
            setApplying(false)
            setProgress('')
        }
    }

    async function handleStart(){
        setError('')
        const journal = `${settings.sessions}/.recording-${getStamp()}`

        try {
            const info = await call('record_start', {folder: journal, still: calibration ? STILL : null, limit})
            active.current = info.folder
            setBaseline({folder: info.folder, lost: mru?.lost ?? 0})
            await call('write_text', {path: `${journal}/meta.json`, content: JSON.stringify(getMeta(info, false), null, 4)})    // JÁ NO INÍCIO: SE O APP CAIR, A GRAVAÇÃO AINDA SE DESCREVE
        }
        catch(failed) {
            setError(String(failed))
        }
    }

    async function handleStop(){
        const missing = recording.still != null ? MINIMUM - recording.elapsed : 0

        if(missing > 0 && !await ask('Parar antes do fim do ciclo', `Faltam ${formatClock(missing)} para a plataforma completar pitch, roll e repouso. Um ensaio incompleto pode não servir para calibrar.`, 'Parar mesmo assim'))
            return

        active.current = null

        try {
            const info = await call('record_stop')
            setPending({journal: info.folder, info, meta: getMeta(info)})
        }
        catch(failed) {
            setError(String(failed))    // O DIÁRIO DEU ERRO: A GRAVAÇÃO PAROU E VOLTA NA LISTA DAS NÃO SALVAS, COM O ERRO
            refreshOrphans()
        }
    }

    async function handleSave(){
        const output = `${folder ?? settings.sessions}/${name}`
        await call('write_text', {path: `${pending.journal}/meta.json`, content: JSON.stringify(pending.meta, null, 4)})
        await startJob('session', 'Pipeline/Session/index.py', [pending.journal, output, `${pending.journal}/meta.json`])
        setPending(null)
        setOrphans(current => current.filter(item => item.path != pending.journal))
    }

    async function handleDiscard(){
        if(!await ask('Descartar a gravação', 'Os dados brutos desta gravação serão apagados.', 'Descartar'))
            return

        await call('remove_folder', {path: pending.journal}).catch(failed => setError(String(failed)))
        setPending(null)
        refreshOrphans()
    }

    async function chooseFolder(){
        const chosen = await open({directory: true, defaultPath: settings.sessions, title: 'Pasta onde salvar a sessão'})

        if(chosen)
            setFolder(chosen)
    }

    const result   = job?.result ?? {}
    const state    = job ? (job.status == 'running' ? 'saving' : 'saved') : pending ? 'pending' : recording ? 'recording' : 'setup'
    const subtitle = SUBTITLES[state] ?? `Escolha o que gravar, conecte ${calibration ? 'o MRU e a plataforma' : 'o MRU'} e clique em Gravar`
    const elapsed  = recording?.elapsed ?? 0
    const unlink   = role => links[role].state != 'off' && <button className='LinkButton' onClick={() => disconnect(role)}>{['synced', 'open'].includes(links[role].state) ? 'desconectar' : 'parar a busca'}</button>

    return (
        <Page title='Aquisição' subtitle={subtitle} className='AcquisitionPage'>
            <div className='Card AcquisitionFlow'>
                {state == 'setup' && (
                    <div className='AcquireSetup'>
                        {orphans.length > 0 && (
                            <div className='Notice warn RecoveredList'>
                                <b>{orphans.length == 1 ? 'Uma gravação não foi salva' : `${orphans.length} gravações não foram salvas`}</b>
                                {orphans.map(item => (
                                    <div key={item.path} className='RecoveredItem'>
                                        <span>{item.name}<small>{item.meta?.reference ? 'calibração' : 'dados'} · {item.meta?.mode ?? '?'} · {formatBytes(item.size)} · {item.recording ? (item.recording.error ? 'parou com erro' : 'parada') : 'interrompida'}</small></span>
                                        <AsyncButton small text='Abrir' variant='light' onClick={() => setPending(getRecovered(item))}/>
                                    </div>
                                ))}
                            </div>
                        )}

                        <div className='AcquireSteps'>
                            <div>
                                <div className='Label'>O que gravar</div>

                                <div className='KindPicker'>
                                    {KINDS.map(item => (
                                        <button key={item.key} className={`KindTile ${item.key == kind ? 'active' : ''}`} onClick={() => setView({kind: item.key})}>
                                            <FontAwesomeIcon icon={item.icon}/>
                                            <span><b>{item.label}</b><small>{item.hint}</small></span>
                                        </button>
                                    ))}
                                </div>
                            </div>

                            <StepCard step={1} name='MRU' state={failure ? {...mruState, detail: failure, alert: true} : mruState} next={next == 0} link={!applying && unlink('mru')}>
                                {!applying && !synced && <div className='StepActions'>{link.state == 'open' ? <AsyncButton small text='Sincronizar' variant='light' onClick={() => sync('mru')}/> : <ConnectControls role='mru' primary/>}</div>}
                                {calibration && (synced || applying) && <div className='StepActions'>{prepared && !applying ? <div className='StepDone'><FontAwesomeIcon icon={faCheck}/>Pronto para o ensaio</div> : <AsyncButton text='Pôr no modo calibração' variant='accent' onClick={() => apply(MODES.find(item => item.key == 'calibration'))} loading={applying}/>}</div>}

                                {!calibration && (synced || applying) && (
                                    <div className='FormatBox'>
                                        <div className='FormatFields'>
                                            <Dropdown label='Modo' value={format.mode} disabled={applying} onChange={value => setFormat({...format, mode: value})} options={MODES.map(item => ({value: item.key, label: item.label}))} search={false}/>
                                            {mode.key != 'calibration' && <Dropdown label='Frequência' value={format.frequency} disabled={applying} onChange={value => setFormat({...format, frequency: value})} options={FREQUENCIES.map(value => ({value, label: `${value} Hz`}))} search={false}/>}
                                            {mode.key != 'calibration' && <Dropdown label='Protocolo' value={format.protocol} disabled={applying} onChange={value => setFormat({...format, protocol: value})} options={PROTOCOLS} search={false}/>}
                                        </div>

                                        <span className='Muted' title={mode.detail}>{mode.detail}</span>
                                        {inMode && !applying ? <div className='StepDone'><FontAwesomeIcon icon={faCheck}/>O MRU já transmite neste modo</div> : <AsyncButton text={mode.key == 'calibration' ? 'Pôr no modo calibração' : `Pôr em ${mode.label} · ${format.frequency} Hz`} variant='accent' onClick={() => apply(mode)} loading={applying}/>}
                                    </div>
                                )}
                            </StepCard>

                            {calibration && (
                                <StepCard step={2} name='Plataforma de referência' state={tableState} next={next == 1} link={unlink('table')}>
                                    <div className='StepActions'>
                                        {['off', 'debug', 'searching'].includes(tableState.key) && <ConnectControls role='table' primary/>}
                                        {tableState.key == 'silent' && <AsyncButton small text='Sincronizar' variant='light' onClick={() => sync('table')}/>}
                                        {tableState.key == 'fault' && <AsyncButton text='Refazer o homing' variant='accent' onClick={() => send('$home!', 'table')}/>}
                                        {tableState.key == 'homing' && <div className='StepDone warn'><span className='Spinner'/>Esperando o homing terminar</div>}
                                        {tableState.key == 'ready' && <div className='StepDone'><FontAwesomeIcon icon={faCheck}/>Pronta para o ensaio</div>}
                                    </div>

                                    <label className={`CheckBox StepDebug ${tableOn ? 'disabled' : ''}`}>
                                        <input type='checkbox' checked={debug} disabled={tableOn} onChange={event => setDebug(event.target.checked)}/>
                                        <span>Sem plataforma: referência em debug<small>só para testar o app com a plataforma desconectada. A calibração sai sem validade.</small></span>
                                    </label>
                                </StepCard>
                            )}

                            {!calibration && (
                                <StepCard step={2} name='Duração' state={durationState} next={next == 1}>
                                    <div className='Segmented wide'>
                                        <span className={limited ? '' : 'on'} onClick={() => setLimited(false)}>Até eu clicar em Parar</span>
                                        <span className={limited ? 'on' : ''} onClick={() => setLimited(true)}>Parar sozinha depois de</span>
                                    </div>

                                    <div className={`LimitFields ${limited ? '' : 'off'}`}>
                                        <input className={`Input mono ${wrong ? 'bad' : ''}`} inputMode='numeric' placeholder='0' disabled={!limited} value={hours} onChange={event => setHours(event.target.value)}/><span>h</span>
                                        <input className={`Input mono ${wrong ? 'bad' : ''}`} inputMode='numeric' placeholder='0' disabled={!limited} value={minutes} onChange={event => setMinutes(event.target.value)}/><span>min</span>
                                    </div>
                                </StepCard>
                            )}
                        </div>

                        <div className='RecordBox'>
                            {(reason || error) && <div className={`RecordReason ${error ? 'bad' : ''}`}>{error || reason}</div>}
                            <AsyncButton text={calibration ? 'Gravar ensaio de calibração' : 'Gravar dados do MRU'} icon={faCircle} variant='red' large onClick={handleStart} disabled={Boolean(reason)}/>
                        </div>
                    </div>
                )}

                {state == 'recording' && (
                    <div className='FlowState'>
                        <div className='RecordingHead'>
                            <span className='Pill bad'><span className='Dot pulse'/>gravando</span>
                            <b>{recording.still != null ? 'Ensaio de calibração' : 'Registro de dados'}</b>
                        </div>

                        <div className='Elapsed'>{formatClock(elapsed)}</div>

                        {recording.still != null && (
                            <>
                                <div className='Phases'>
                                    {PHASES.map((phase, index) => {
                                        const done = elapsed >= phase.end
                                        const now  = !done && elapsed >= phase.start
                                        return (
                                            <div key={phase.label} className={`Phase ${done ? 'done' : now ? 'now' : ''}`}>
                                                <span className='PhaseMark'>{done ? <FontAwesomeIcon icon={faCheck}/> : index + 1}</span>
                                                <span>{phase.label}</span>
                                                <div className='PhaseBar'><div style={{width: `${100 * Math.min(1, Math.max(0, (elapsed - phase.start) / (phase.end - phase.start)))}%`}}/></div>
                                                <span className='PhaseTime'>{now ? `faltam ${formatClock(phase.end - elapsed)}` : formatClock(phase.end - phase.start)}</span>
                                            </div>
                                        )
                                    })}
                                </div>

                                <div className={`Notice ${elapsed >= MINIMUM ? 'ok' : 'info'}`}>{elapsed >= MINIMUM ? <><b>Ciclo completo.</b> Já pode parar a gravação.</> : <>Não pare ainda: faltam <b>{formatClock(MINIMUM - elapsed)}</b> para completar o ciclo.</>}</div>
                            </>
                        )}

                        {recording.still == null && (
                            <div className='Notice info'>{recording.limit ? <>Para sozinha em <b>{formatSpan(recording.limit)}</b>. Faltam {formatClock(recording.limit - elapsed)}.</> : <><b>Sem limite de tempo.</b> O app grava até você clicar em Parar, mesmo que leve dias.</>}</div>
                        )}

                        <div className='Facts wide'>
                            <span>Início</span><b>{new Date(recording.started * 1000).toLocaleString('pt-BR', {day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit'})}</b>
                            <span>MRU</span><b>{(recording.rows.target ?? 0).toLocaleString('pt-BR')} linhas · {Math.round(mru?.rate ?? 0)} Hz · {lost} perdidas</b>
                            {recording.rows.reference != null && <><span>Plataforma</span><b>{recording.rows.reference.toLocaleString('pt-BR')} linhas · {Math.round(table?.rate ?? 0)} Hz</b></>}
                            {recording.still != null && recording.rows.reference == null && <><span>Referência</span><b>{NAMES.debug}</b></>}
                            <span>Formato</span><b>{stream ?? 'parado'}</b>
                        </div>

                        {!recording.awake && <div className='Notice warn'>Não consegui impedir a suspensão do PC: desative a suspensão automática nas configurações de energia.</div>}

                        <div className='Spacer'/>
                        <AsyncButton text='Parar gravação' icon={faStop} variant='red' large onClick={handleStop}/>
                    </div>
                )}

                {state == 'pending' && (
                    <div className='FlowState'>
                        <div className='Numbered done'><span>✓</span>{pending.meta.reference ? 'Ensaio de calibração encerrado' : 'Registro de dados encerrado'}</div>

                        <div className='Facts wide'>
                            <span>Duração</span><b>{formatDuration(pending.info.elapsed)}</b>
                            <span>Formato</span><b>{pending.meta.mode ?? '—'}</b>
                            <span>Linhas do MRU</span><b>{pending.info.rows.target?.toLocaleString('pt-BR') ?? '—'}</b>
                            {pending.meta.reference && <><span>Referência</span><b>{NAMES[pending.meta.reference]}</b></>}
                            {pending.meta.reference == 'table' && <><span>Linhas da plataforma</span><b>{pending.info.rows.reference?.toLocaleString('pt-BR') ?? '—'}</b></>}
                            {pending.meta.reference == 'table' && <><span>Ciclo da plataforma</span><b>{pending.info.released == null || pending.info.elapsed < pending.info.released ? '—' : pending.info.elapsed >= MINIMUM ? 'completo' : 'incompleto'}</b></>}
                        </div>

                        <div className='FlowWarnings'>
                            {pending.meta.warnings.map((warning, index) => <div key={index} className='Notice warn'>{warning}</div>)}
                        </div>

                        <label className='Field'>
                            <span className='Label'>Nome da sessão</span>
                            <input className='Input' value={name} onChange={event => setName(event.target.value.replace(/[\\/]/g, '-'))}/>
                        </label>

                        <div className='Field'>
                            <span className='Label'>Pasta</span>
                            <div className='Row'>
                                <input className='Input Grow' readOnly value={folder ?? `${settings.sessions} (padrão)`} title={folder ?? settings.sessions}/>
                                <AsyncButton small text='Escolher…' variant='light' onClick={chooseFolder}/>
                            </div>
                        </div>

                        {python?.missing?.length > 0 && <div className='Notice warn'>O Python configurado não tem {python.missing.join(', ')}: ajuste em Ajustes antes de salvar.</div>}

                        <div className='Actions end'>
                            <AsyncButton text='Descartar' variant='ghost' onClick={handleDiscard}/>
                            <AsyncButton text='Salvar sessão' onClick={handleSave} disabled={!name.trim() || python?.error}/>
                        </div>
                    </div>
                )}

                {state == 'saving' && (
                    <div className='FlowState'>
                        <div className='Numbered'><span className='Spinner'/>Salvando a sessão</div>
                        <div className='Muted'>{job.stage} · {job.message}</div>
                        <div className='Progress'><div style={{width: `${job.steps ? 100 * job.step / job.steps : 10}%`}}/></div>
                    </div>
                )}

                {state == 'saved' && (
                    <div className='FlowState'>
                        <div className={`Numbered ${job.status == 'done' ? 'done' : ''}`}><span>{job.status == 'done' ? '✓' : '!'}</span>{job.status != 'done' ? 'Falha ao salvar' : result.calibration ? 'Sessão de calibração salva' : 'Dados salvos'}</div>

                        {job.status != 'done' && <div className='Notice bad'>{job.error ?? 'o script terminou com erro'}<pre className='mono'>{job.log.slice(-6).join('\n')}</pre></div>}

                        {job.status == 'done' && (
                            <>
                                <div className='Muted mono FlowPath'>{result.columns ? `${result.folder}/mru.csv` : result.folder}</div>

                                {result.columns ? (
                                    <div className='Facts wide'>
                                        <span>Linhas</span><b>{result.samples?.target?.toLocaleString('pt-BR') ?? '—'}</b>
                                        <span>Formato</span><b>{result.mode ?? '—'}</b>
                                        <span>Duração</span><b>{formatDuration(result.duration)}</b>
                                        <span>Colunas</span><b className='small mono'>{result.columns.join(', ')}</b>
                                    </div>
                                ) : (
                                    <div className='Facts wide'>
                                        <span>Amostras do MRU</span><b>{result.samples?.target?.toLocaleString('pt-BR') ?? '—'}</b>
                                        <span>Amostras da plataforma</span><b>{result.samples?.reference?.toLocaleString('pt-BR') ?? '—'}</b>
                                        <span>data.csv</span><b>{result.calibration ? `${result.data.toLocaleString('pt-BR')} linhas · ${result.static.toLocaleString('pt-BR')} paradas · ${result.rate} Hz` : 'não gerado'}</b>
                                        <span>Referência</span><b>{NAMES[result.reference] ?? '—'}</b>
                                        <span>Duração</span><b>{formatDuration(result.duration)}</b>
                                    </div>
                                )}

                                <div className='FlowWarnings'>
                                    {result.warnings?.map((warning, index) => <div key={index} className={`Notice ${warning.startsWith('referência em debug') ? 'info' : 'warn'}`}>{warning}</div>)}
                                </div>
                            </>
                        )}

                        <div className='Actions end'>
                            {job.status == 'done' && <AsyncButton small text='Abrir pasta' variant='light' onClick={() => call('open_path', {path: result.folder})}/>}
                            <AsyncButton small text='Nova gravação' variant='light' onClick={() => clearJob('session')}/>
                            {result.calibration && <AsyncButton small text='Calibrar esta sessão' onClick={() => { setSelection(current => ({...current, session: result.folder})); clearJob('session'); navigate('/Calibration') }}/>}
                        </div>
                    </div>
                )}
            </div>

            <div className='Card AcquisitionChart'>
                <div className='Toolbar'>
                    <QuantityPicker value={view.chart} onChange={chart => setView({chart})}/>
                    <div className='Spacer'/>

                    <div className='Segmented'>
                        {WINDOWS.map(option => <span key={option.value} className={view.seconds == option.value ? 'on' : ''} onClick={() => setView({seconds: option.value})}>{option.label}</span>)}
                    </div>
                </div>

                <LiveChart lines={lines} unit={quantity.unit} digits={quantity.digits} seconds={view.seconds} empty={IDLE.includes(link.state) ? 'conecte o MRU no quadro ao lado' : 'o MRU não está transmitindo'}/>
            </div>

            {confirmation}
        </Page>
    )
}
