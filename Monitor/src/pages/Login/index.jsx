import { useState } from 'react'
import { FontAwesomeIcon } from '@fortawesome/react-fontawesome'
import { faCircleDot, faEnvelope, faEye, faEyeSlash, faFlask, faIndustry, faLock, faRightToBracket, faShieldHalved } from '@fortawesome/free-solid-svg-icons'
import AsyncButton from '../../components/AsyncButton'
import Logo from '../../components/Logo'
import { call, setStored, APP_VERSION } from '../../utils'
import './styles.css'

const ACCESS = 30 * 24 * 3600 * 1000    // ms QUE O LOGIN FICA LEMBRADO NESTE PC, CONTADOS DO MOMENTO EM QUE ENTROU

const STEPS = [
    {icon: faCircleDot, label: 'Aquisição', text: 'grava o ensaio do MRU na plataforma de referência'},
    {icon: faFlask, label: 'Calibração', text: 'calcula os ajustes e emite o certificado'},
    {icon: faIndustry, label: 'Produção', text: 'grava a calibração no MRU pela serial'}
]


// O APP SÓ ABRE COM O ACESSO DO POLO; QUEM CONFERE É O BACKEND, QUE GUARDA SÓ O HASH DA SENHA
export default function LoginPage({onLogin}){
    const [email, setEmail]       = useState('')
    const [password, setPassword] = useState('')
    const [visible, setVisible]   = useState(false)
    const [error, setError]       = useState('')

    async function handleLogin(){
        const user = email.trim().toLowerCase()

        if(!await call('login', {email: user, password})){
            setError('E-mail ou senha incorretos.')
            return
        }

        setStored('access', {user, until: Date.now() + ACCESS})
        onLogin(user)
    }

    function handleChange(setter){
        return event => {
            setter(event.target.value)
            setError('')
        }
    }

    return (
        <main className='LoginPage'>
            <section className='LoginBrand'>
                <div className='LoginMark'>
                    <Logo size={64}/>
                    <div>MRU Monitor<span>Kernel-120 · {APP_VERSION}</span></div>
                </div>

                <div className='LoginPitch'>
                    <h1>Do ensaio ao MRU calibrado, num só lugar.</h1>
                    <p>Monitoramento, aquisição, calibração e produção do MRU, com o diagnóstico do aparelho em todas as telas.</p>
                </div>

                <ol className='LoginSteps'>
                    {STEPS.map(step => (
                        <li key={step.label}>
                            <span><FontAwesomeIcon icon={step.icon}/></span>
                            <div><b>{step.label}</b><small>{step.text}</small></div>
                        </li>
                    ))}
                </ol>

                <div className='LoginFooter'>Polo de Inovação Campos dos Goytacazes · IFF · EMBRAPII</div>

                <svg className='LoginWaves' viewBox='0 0 600 160' preserveAspectRatio='none' aria-hidden='true'>
                    <path d='M0 70 C 100 40 200 40 300 70 S 500 100 600 70'/>
                    <path d='M0 100 C 100 70 200 70 300 100 S 500 130 600 100'/>
                    <path d='M0 130 C 100 100 200 100 300 130 S 500 160 600 130'/>
                </svg>
            </section>

            <section className='LoginPanel'>
                <form className='LoginCard' onSubmit={event => event.preventDefault()}>
                    <h2>Entrar</h2>
                    <p className='Muted'>Use o acesso do polo para abrir o MRU Monitor.</p>

                    <label className='Field'>
                        <span className='Label'>E-mail</span>
                        <span className='LoginInput'>
                            <FontAwesomeIcon icon={faEnvelope}/>
                            <input className='Input' type='email' autoComplete='username' autoFocus placeholder='nome@polo.picg.com' value={email} onChange={handleChange(setEmail)}/>
                        </span>
                    </label>

                    <label className='Field'>
                        <span className='Label'>Senha</span>
                        <span className='LoginInput'>
                            <FontAwesomeIcon icon={faLock}/>
                            <input className='Input' type={visible ? 'text' : 'password'} autoComplete='current-password' placeholder='••••••••' value={password} onChange={handleChange(setPassword)}/>
                            <button type='button' className='LoginReveal' title={visible ? 'Esconder a senha' : 'Mostrar a senha'} onClick={() => setVisible(!visible)}><FontAwesomeIcon icon={visible ? faEyeSlash : faEye}/></button>
                        </span>
                    </label>

                    <AsyncButton text='Entrar' icon={faRightToBracket} variant='accent' large onClick={handleLogin} disabled={!email.trim() || !password}/>
                    <div className={`LoginNote ${error ? 'bad' : ''}`}><FontAwesomeIcon icon={faShieldHalved}/><span className='Lines2'>{error || 'Acesso restrito à equipe do polo. Este computador lembra o acesso por 30 dias.'}</span></div>    {/* O ERRO NO LUGAR DA NOTA: O CARTÃO NÃO CRESCE */}
                </form>
            </section>
        </main>
    )
}
