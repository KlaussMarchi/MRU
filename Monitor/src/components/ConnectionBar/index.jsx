import { useDevice, useLive } from '../../contexts/DeviceContext'
import { BAUDS } from '../../utils'
import AsyncButton from '../AsyncButton'
import Select from '../Select'
import './styles.css'

const TONES   = {synced: 'ok', streaming: 'ok', open: 'warn', silent: 'warn', searching: 'warn', syncing: 'warn', rebooting: 'warn', error: 'bad', waiting: '', off: ''}
const NAMES   = {synced: 'sincronizado', streaming: 'transmitindo', open: 'porta aberta', silent: 'sem dados', searching: 'procurando', syncing: 'sincronizando', rebooting: 'reiniciando', error: 'falhou', waiting: 'aguardando', off: 'desconectado'}
const WORKING = ['searching', 'syncing', 'rebooting']
const IDLE    = ['off', 'error', 'waiting']


// PORTA, BAUD DO MRU E CONECTAR: AS ESCOLHAS FICAM GUARDADAS PARA A BUSCA AUTOMÁTICA
export function ConnectControls({role, text = 'Conectar', primary = false}){
    const {links, ports, choices, refreshPorts, setChoice, getChoice, connect} = useDevice()
    const {port, baud} = choices[role]
    const usb = ports.find(item => item.name == port)?.kind == 'usb'

    return (
        <>
            <Select className='BarSelect' compact value={port} onChange={value => setChoice(role, {port: value})} onOpen={refreshPorts} title='Porta' options={[{value: 'auto', label: 'Porta automática'}, ...ports.map(item => ({value: item.name, label: item.label}))]}/>

            {role == 'mru' && (
                <Select className='BarSelect narrow' compact search={false} value={baud} disabled={usb} onChange={value => setChoice(role, {baud: value})} title='Baud rate' options={[{value: 'auto', label: usb ? 'USB nativo' : 'Baud auto'}, ...BAUDS.map(value => ({value: String(value), label: String(value)}))]}/>
            )}

            <AsyncButton small={!primary} variant={primary ? 'accent' : 'dark'} text={text} onClick={() => connect(role, getChoice(role))} loading={WORKING.includes(links[role].state)}/>
        </>
    )
}


// PORTA, BAUD E ESTADO DE UM PAPEL NUMA CAIXA DE LARGURA FIXA: SEM CONEXÃO MOSTRA AS ESCOLHAS, GUARDADAS PARA A BUSCA AUTOMÁTICA, E "parar" DEIXA AS PORTAS EM PAZ
export default function ConnectionBar({role = 'mru'}){
    const {links, discovery, disconnect, sync} = useDevice()
    const {stats} = useLive()
    const link    = links[role]
    const active  = !IDLE.includes(link.state)
    const working = WORKING.includes(link.state)
    const rate    = stats[role]?.rate ?? 0
    const state   = role == 'table' && link.state == 'open' ? (rate > 0 ? 'streaming' : 'silent') : link.state
    const pulse   = working || link.busy
    const detail  = working ? discovery || link.message : !active ? (link.busy ? discovery : link.message) : `${link.simulated ? `${link.label ?? 'simulado'}` : link.label ?? link.port}${link.kind == 'converter' ? ` · ${link.baud} bps` : ''} · ${Math.round(rate)} Hz`

    return (
        <div className={`ConnectionBar ${active ? 'active' : ''}`}>
            <span className={`Pill ${TONES[state]}`} title={link.message}><span className={`Dot ${pulse ? 'pulse' : ''}`}/>{NAMES[state]}</span>
            <span className='ConnectionDetail' title={detail}>{detail}</span>
            {['waiting', 'error'].includes(link.state) && <button className='LinkButton' title='Para a busca automática até o próximo Conectar' onClick={() => disconnect(role)}>parar</button>}
            {!active && <ConnectControls role={role}/>}
            {active && link.state != 'synced' && <AsyncButton small text='Sincronizar' variant='light' onClick={() => sync(role)} loading={working}/>}
            {active && <AsyncButton small text='Desconectar' variant='ghost' onClick={() => disconnect(role)} disabled={working}/>}
        </div>
    )
}
