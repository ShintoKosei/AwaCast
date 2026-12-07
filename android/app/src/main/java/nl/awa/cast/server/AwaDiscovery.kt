package nl.awa.cast.server

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.util.Log

object AwaDiscovery {
    private var nsd: NsdManager? = null
    private var listener: NsdManager.RegistrationListener? = null

    fun register(
        context: Context,
        streamPort: Int,
        protocol: String,
        controlPort: Int = 8080,
        source: String = "camera",
    ) {
        if (listener != null) return
        val info = NsdServiceInfo().apply {
            serviceName = "AwaCast-${Build.MODEL}"
            serviceType = "_awacast._tcp."
            setPort(streamPort)
            setAttribute("proto", protocol)   // "MJPEG" or "H264_RTSP" / "RTSP"
            setAttribute("stream_port", streamPort.toString())
            setAttribute("control_port", controlPort.toString())
            setAttribute("source", source)    // "camera" or "screen"
            setAttribute("ver", "2")
        }
        listener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(i: NsdServiceInfo?) {Log.d("AWA", "NSD registered: ${i?.serviceName}")}
            override fun onRegistrationFailed(i: NsdServiceInfo?, e: Int){ Log.e("AWA", "NSD reg failed $e") }
            override fun onServiceUnregistered(i: NsdServiceInfo) {}
            override fun onUnregistrationFailed(i: NsdServiceInfo, e: Int) {}
        }
        nsd = (context.getSystemService(Context.NSD_SERVICE) as NsdManager).also {
            it.registerService(info, NsdManager.PROTOCOL_DNS_SD, listener)
        }
    }

    fun unregister() {
        listener?.let { runCatching { nsd?.unregisterService(it) } }
        listener = null
    }
}