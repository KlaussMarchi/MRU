import { useEffect, useRef, useState } from 'react'
import { useLocation } from 'react-router-dom'
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome'
import { faArrowUpRightFromSquare, faCircleCheck, faCircleXmark, faCompass, faFilePdf, faMicrochip, faPlug, faRotate, faTriangleExclamation } from '@fortawesome/free-solid-svg-icons'
import Page from '../../components/Page'
import AsyncButton from '../../components/AsyncButton'
import { useDevice } from '../../contexts/DeviceContext'
import { useGlobalContext } from '../../contexts/GlobalContext'
import { call } from '../../utils'
import { DRIVERS, fromWindowsUpdate } from '../../utils/diagnostics'
import './styles.css'

const GUI   = 'Kernel/IMU_GUI/IMU_GUI.exe'    // EM src-tauri/apps, QUE SÓ O INSTALADOR DO WINDOWS LEVA
const DOCS  = [
    {name: 'Manual do IMU GUI', hint: 'Inertial Labs · revisão 2.35, maio de 2025', path: 'Kernel/Docs/IMU_GUI_UserManual.pdf'},
    {name: 'ICD do Kernel-120', hint: 'pacotes, comandos e eixos · revisão 1.42', path: 'Kernel/Docs/Kernel_ICD.pdf'}
]
const FACTS = [['Versão', '24/09/2024'], ['Conexão', 'conversor RS232/RS422'], ['Baud', 'Auto, em Test Options'], ['Sistema', 'Windows, sem instalar']]
const STEPS = [
    'Ligue o Kernel ao PC pelo conversor USB–RS232/RS422 e alimente-o',
    'No IMU GUI, abra Test Options, escolha a porta COM e clique em Auto no baud',
    'Parameters → Read parameters antes de mudar; Write parameters grava no Kernel',
    'Feche o IMU GUI antes de conectar o MRU aqui: a porta abre em um programa por vez'
]


// OS CONVERSORES LIGADOS E O DRIVER DE CADA CHIP; focus VEIO DA FAIXA DE DIAGNÓSTICO E JÁ CONSERTA O PRIMEIRO CONVERSOR SEM O DRIVER CERTO
function DriverCard({focus}){
    const {os, bridges, ports, checkDrivers, refreshPorts} = useDevice()
    const [state, setState] = useState(null)
    const started = useRef(false)
    const windows = os == 'windows'
    const missing = bridges.filter(bridge => !bridge.ready)
    const swapped = bridges.filter(fromWindowsUpdate)
    const wrong   = [...missing, ...swapped].map(bridge => bridge.chip)
    const status  = !os ? null : !windows ? ['ok', 'já vêm no sistema'] : missing.length ? ['bad', `falta o ${DRIVERS[missing[0].chip]?.label ?? missing[0].chip}`] : swapped.length ? ['warn', 'CH340 do Windows Update'] : bridges.length ? ['ok', 'tudo instalado'] : ['', 'nenhum conversor ligado']

    const devices = windows
        ? bridges.map(bridge => ({key: bridge.name, tone: !bridge.ready ? 'missing' : fromWindowsUpdate(bridge) ? 'swapped' : 'ready', title: bridge.name, text: !bridge.ready ? `sem driver · ${DRIVERS[bridge.chip]?.label ?? bridge.chip}` : `${DRIVERS[bridge.chip]?.label ?? bridge.chip} · driver ${bridge.version ?? 'instalado'}${fromWindowsUpdate(bridge) ? ' do Windows Update' : ''}`}))
        : ports.filter(port => !port.name.startsWith('sim:')).map(port => ({key: port.name, tone: 'ready', title: port.label, text: `${DRIVERS[port.chip]?.label ?? 'conversor'} · driver do sistema`}))

    useEffect(() => {
        refreshPorts()

        if(windows)
            checkDrivers()
    }, [windows])

    useEffect(() => {
        if(!focus || !windows || started.current)
            return

        started.current = true
        checkDrivers().then(list => list.find(bridge => !bridge.ready || fromWindowsUpdate(bridge))).then(bridge => bridge && install(bridge.chip))
    }, [focus, windows])

    async function verify(){
        await Promise.all([refreshPorts(), windows ? checkDrivers() : null])
    }

    async function install(chip){
        const driver = DRIVERS[chip]

        if(driver.app){
            setState({tone: 'info', chip, text: `Abrindo o instalador do ${driver.label}: clique em Sim no aviso do Windows.`})
            return call('app_open', {path: driver.app}).then(() => setState({tone: 'info', chip, text: `O instalador do ${driver.label} abriu: siga os passos e depois clique em Verificar.`}), error => setState({tone: 'bad', chip, text: String(error)}))
        }

        setState({tone: 'info', chip, text: 'Consertando: clique em Sim no aviso do Windows e espere (até 1 minuto).'})
        let summary = ''

        try {
            summary = await call('driver_install', {chip})
        }
        catch(error) {
            return setState({tone: 'bad', chip, text: String(error)})
        }

        const list = await checkDrivers()
        const done = !list.some(bridge => bridge.chip == chip && (!bridge.ready || fromWindowsUpdate(bridge)))
        setState({tone: done ? 'ok' : 'warn', chip, text: done ? `Pronto: ${summary}. Se a porta não aparecer em segundos, tire e ponha o cabo USB.` : `${summary}, mas o Windows ainda não trocou o driver do conversor ligado: tire e ponha o cabo USB e clique em Verificar.`})
    }

    return (
        <div className={`Card AppsCard ${focus ? 'AppsFocus' : ''}`}>
            <div className='AppsHead'>
                <span className='AppsIcon'><FontAwesomeIcon icon={faPlug}/></span>
                <div className='AppsTitle'>
                    <b>Drivers USB-serial</b>
                    <span>o que o computador precisa para abrir a porta do MRU e da plataforma</span>
                </div>
                {status && <span className={`Pill ${status[0]}`}>{status[1]}</span>}
            </div>

            <div className='AppsScroll Scroll'>
                <p className='AppsLead'>
                    {windows
                        ? 'Sem o driver do conversor o Windows não cria a porta COM, e o MRU não aparece em nenhuma tela. O USB nativo do MRU já vem no Windows 10 e 11; os outros três o app instala. O CH340 que o Windows Update põe sozinho (3.8 ou mais novo) não funciona com alguns lotes: a porta aparece, mas não abre.'
                        : <>No Linux os drivers do USB nativo, do FTDI, do CP210x e do CH340 já vêm no kernel, e os instaladores abaixo são só do Windows. Sem porta, confira o cabo (de dados, não só de carga) e a permissão: <code>sudo usermod -aG dialout $USER</code> e entre de novo na sessão.</>}
                </p>

                <div className='AppsSection'>
                    <span className='Label'>Conectados agora</span>
                    <button className='LinkButton' onClick={verify}><FontAwesomeIcon icon={faRotate}/> Verificar</button>
                </div>

                <div className='AppsList'>
                    {devices.length ? devices.map(device => (
                        <div key={device.key} className={`AppsRow ${device.tone}`}>
                            <span className='AppsRowIcon'><FontAwesomeIcon icon={device.tone == 'missing' ? faCircleXmark : device.tone == 'swapped' ? faTriangleExclamation : faCircleCheck}/></span>
                            <span className='AppsRowText'><b title={device.title}>{device.title}</b><span>{device.text}</span></span>
                        </div>
                    )) : <div className='AppsEmpty'>nenhum conversor ligado: confira o cabo e se o MRU ou a placa estão alimentados</div>}
                </div>

                <div className='AppsSection'>
                    <span className='Label'>Drivers</span>
                </div>

                <div className='AppsList'>
                    {Object.entries(DRIVERS).map(([chip, driver]) => (
                        <div key={chip} className={`AppsRow ${wrong.includes(chip) ? 'attention' : ''}`}>
                            <span className='AppsRowIcon'><FontAwesomeIcon icon={faMicrochip}/></span>
                            <span className='AppsRowText'><b>{driver.label}</b><span>{driver.hint}</span></span>
                            {driver.builtin
                                ? <span className='Pill'>vem no Windows</span>
                                : <AsyncButton small variant={wrong.includes(chip) ? 'accent' : 'light'} text={swapped.some(bridge => bridge.chip == chip) ? 'Consertar' : 'Instalar'} disabled={!windows} title={windows ? '' : 'só no Windows'} onClick={() => install(chip)}/>}
                        </div>
                    ))}
                </div>

                {state && (
                    <div className={`Notice ${state.tone} AppsNotice`}>
                        {state.text}
                        <ol>{DRIVERS[state.chip].steps.map(step => <li key={step}>{step}</li>)}</ol>
                    </div>
                )}
            </div>
        </div>
    )
}


// O PROGRAMA OFICIAL DO KERNEL-120: FALA DIRETO COM O KERNEL, SEM O ESP32 DO MRU NO MEIO, PARA LER, MUDAR E GRAVAR OS PARÂMETROS DELE
function KernelCard(){
    const {os} = useDevice()
    const {defaults} = useGlobalContext()
    const [state, setState] = useState(null)
    const windows = os == 'windows'

    async function openGui(){
        setState({tone: 'info', text: 'Abrindo o IMU GUI: na primeira vez o app copia o programa para a pasta do usuário.'})

        try {
            await call('app_open', {path: GUI})
            setState({tone: 'ok', text: 'O IMU GUI abriu.'})
        }
        catch(error) {
            setState({tone: 'bad', text: String(error)})
        }
    }

    async function openDoc(doc){
        await call('open_path', {path: `${defaults.apps}/${doc.path}`}).catch(error => setState({tone: 'bad', text: `${doc.name} não abriu: ${error}`}))
    }

    return (
        <div className='Card AppsCard'>
            <div className='AppsHead'>
                <span className='AppsIcon kernel'><FontAwesomeIcon icon={faCompass}/></span>
                <div className='AppsTitle'>
                    <b>IMU GUI</b>
                    <span>o programa da Inertial Labs para o Kernel-120</span>
                </div>
                <span className={`Pill ${windows ? 'info' : ''}`}>{windows ? 'vem com o app' : 'só no Windows'}</span>
            </div>

            <div className='AppsScroll Scroll'>
                <div className='AppsHero'>
                    <p>Lê e grava os parâmetros do Kernel, mostra os dados ao vivo e grava ensaios, direto pelo conversor. O Kernel montado no MRU fala com o ESP32 pela UART1: o IMU GUI é para o Kernel ligado ao PC.</p>
                    <AsyncButton variant='accent' icon={faArrowUpRightFromSquare} text='Abrir o IMU GUI' disabled={!windows} title={windows ? '' : 'o IMU GUI do Linux está em Documents/KernelSensor/GUI'} onClick={openGui}/>
                </div>

                <div className='AppsFacts'>
                    {FACTS.map(([label, value]) => <div key={label}><span>{label}</span><b>{value}</b></div>)}
                </div>

                <div className='AppsSection'><span className='Label'>Para falar com o Kernel</span></div>
                <ol className='AppsSteps'>{STEPS.map((step, index) => <li key={step}><span>{index + 1}</span>{step}</li>)}</ol>

                <div className='AppsSection'><span className='Label'>Documentos</span></div>

                <div className='AppsList'>
                    {DOCS.map(doc => (
                        <div key={doc.path} className='AppsRow'>
                            <span className='AppsRowIcon pdf'><FontAwesomeIcon icon={faFilePdf}/></span>
                            <span className='AppsRowText'><b>{doc.name}</b><span>{doc.hint}</span></span>
                            <AsyncButton small variant='light' text='Abrir' disabled={!defaults} onClick={() => openDoc(doc)}/>
                        </div>
                    ))}
                </div>

                {state && <div className={`Notice ${state.tone} AppsNotice`}>{state.text}</div>}
            </div>
        </div>
    )
}


export default function AppsPage(){
    const location = useLocation()

    return (
        <Page title='Aplicativos' subtitle='Drivers dos cabos USB no Windows e o programa do Kernel-120' className='AppsPage'>
            <DriverCard focus={Boolean(location.state?.driver)}/>
            <KernelCard/>
        </Page>
    )
}
