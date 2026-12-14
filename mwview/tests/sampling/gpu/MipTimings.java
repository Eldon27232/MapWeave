package checks;

import com.mojang.blaze3d.pipeline.RenderPipeline;
import com.mojang.blaze3d.systems.CommandEncoder;
import com.mojang.blaze3d.textures.GpuSampler;
import com.mojang.blaze3d.textures.GpuTextureView;
import java.util.OptionalInt;
import java.util.OptionalLong;

/** Isolated Polydium 1.4.39 test only. Vulkan timestamp queries bracket each draw, not CPU queueing. */
final class MipTimings {
    private static Object field(Object obj,String name) throws ReflectiveOperationException {
        var f=obj.getClass().getDeclaredField(name);
        f.setAccessible(true);
        return f.get(obj);
    }

    private static double period(Object vk) throws Exception {
        Class<?> properties=Class.forName("org.lwjgl.vulkan.VkPhysicalDeviceProperties");
        try(var info=(AutoCloseable)properties.getMethod("calloc").invoke(null)) {
            var physical=vk.getClass().getMethod("getPhysicalDevice").invoke(vk);
            Class.forName("org.lwjgl.vulkan.VK10").getMethod("vkGetPhysicalDeviceProperties",
                    Class.forName("org.lwjgl.vulkan.VkPhysicalDevice"),properties).invoke(null,physical,info);
            var limits=properties.getMethod("limits").invoke(info);
            return (float)limits.getClass().getMethod("timestampPeriod").invoke(limits);
        }
    }

    static void check(int n, CommandEncoder cmd, RenderPipeline pipe, GpuTextureView input,
                      GpuSampler sampler, GpuTextureView output) throws Exception {
        Object backend=field(cmd,"backend"), device=field(backend,"device");
        double nanos=period(device.getClass().getMethod("vkDevice").invoke(device));
        var alloc=device.getClass().getMethod("createTimestampQueryPool",int.class);
        var stamp=backend.getClass().getMethod("writeTimestamp",alloc.getReturnType(),int.class);
        int[] sequence={1,2,3,4,5,6,5,4,3,2,1,0};
        int rounds=16, queries=2*rounds*sequence.length;
        try(var pool=(AutoCloseable)alloc.invoke(device,queries)) {
            int index=0;
            for(int r=-1;r<rounds;r++) for(int level:sequence) {
                if(r>=0) stamp.invoke(backend,pool,index++);
                try(var pass=cmd.createRenderPass(()->"LOD time",output,OptionalInt.of(0))) {
                    pass.setPipeline(pipe);
                    pass.bindTexture("Sampler0",input,sampler);
                    pass.draw(3*(level+1),3);
                }
                if(r>=0) stamp.invoke(backend,pool,index++);
            }
            try(var fence=cmd.createFence()) {
                if(!fence.awaitCompletion(3_000_000_000L))throw new AssertionError("LOD timer deadline");
            }
            var stamps=(OptionalLong[])pool.getClass().getMethod("getValues",int.class,int.class).invoke(pool,0,queries);
            double[] max=new double[7];
            for(int i=0;i<queries;i+=2) {
                int l=sequence[(i/2)%sequence.length];
                long duration=stamps[i+1].orElseThrow()-stamps[i].orElseThrow();
                if(duration<=0)throw new AssertionError("invalid timestamps");
                max[l]=Math.max(max[l],duration*nanos/1000.0);
            }
            System.out.printf("VERIFY MW%d GPU 512x24 %d transitions period_ns=%.3f L0..L6 max_us=%s%n",
                n*n,queries/2,nanos,java.util.Arrays.toString(max));
        }
    }
}
