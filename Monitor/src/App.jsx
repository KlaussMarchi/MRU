import { useState } from 'react'
import { HashRouter, Routes, Route } from 'react-router-dom'
import { GlobalProvider } from './contexts/GlobalContext'
import { getStored } from './utils'
import { DeviceProvider } from './contexts/DeviceContext'
import SideBar from './components/SideBar'
import HomePage from './pages/Home'
import MonitorPage from './pages/Monitor'
import AcquisitionPage from './pages/Acquisition'
import CalibrationPage from './pages/Calibration'
import ProductionPage from './pages/Production'
import DevicePage from './pages/Device'
import SettingsPage from './pages/Settings'
import HMSPage from './pages/HMS'
import AppsPage from './pages/Apps'
import LoginPage from './pages/Login'


// LEMBRADO NESTE PC ATÉ O until QUE O LOGIN GRAVOU: PASSADO DELE, O APP PEDE O ACESSO DE NOVO
function getAccess(){
    const access = getStored('access', null)
    return access?.until > Date.now() ? access.user : null
}


export default function App(){
    const [user, setUser] = useState(() => getAccess())

    if(!user)
        return <LoginPage onLogin={setUser}/>

    return (
        <GlobalProvider>
            <DeviceProvider>
                <HashRouter>
                    <div className='MainContainer'>
                        <SideBar/>

                        <Routes>
                            <Route path='/'            element={<HomePage/>}/>
                            <Route path='/Monitor'     element={<MonitorPage/>}/>
                            <Route path='/Acquisition' element={<AcquisitionPage/>}/>
                            <Route path='/Calibration' element={<CalibrationPage/>}/>
                            <Route path='/Production'  element={<ProductionPage/>}/>
                            <Route path='/Device'      element={<DevicePage/>}/>
                            <Route path='/Settings'    element={<SettingsPage/>}/>
                            <Route path='/HMS'         element={<HMSPage/>}/>
                            <Route path='/Apps'        element={<AppsPage/>}/>
                        </Routes>
                    </div>
                </HashRouter>
            </DeviceProvider>
        </GlobalProvider>
    )
}
